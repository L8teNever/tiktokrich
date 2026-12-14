//! Alles rund um die Claude-Code-CLI: Umgebung, Login-Status, Abmelden, Token, Modell-Liste.

use std::process::Stdio;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::process::Command;

use crate::config::Config;
use crate::App;

/// Aliase, falls Anthropics Modell-Liste nicht abrufbar ist – die CLI löst sie selbst auf
const FALLBACK_MODELS: [(&str, &str); 3] = [("opus", "Claude Opus"), ("sonnet", "Claude Sonnet"), ("haiku", "Claude Haiku")];
const MODELS_MAX_AGE: Duration = Duration::from_secs(6 * 3600);

/// CLI-Aufruf mit unserem Login-Ordner
pub fn command(cfg: &Config) -> Command {
    let mut c = Command::new(&cfg.claude_bin);
    c.current_dir(cfg.work_dir())
        .env("CLAUDE_CONFIG_DIR", cfg.claude_dir())
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1")
        .env("CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS", "1")
        .env_remove("ANTHROPIC_API_KEY")
        .kill_on_drop(true);
    match pasted_token(cfg) {
        Some(t) => c.env("CLAUDE_CODE_OAUTH_TOKEN", t),
        None => c.env_remove("CLAUDE_CODE_OAUTH_TOKEN"),
    };
    c
}

fn pasted_token(cfg: &Config) -> Option<String> {
    std::fs::read_to_string(cfg.token_file()).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// Access-Token des Logins (für die Modell-Liste); die CLI erneuert ihn selbst, wenn sie läuft
fn access_token(cfg: &Config) -> Option<String> {
    pasted_token(cfg).or_else(|| {
        let raw = std::fs::read_to_string(cfg.claude_dir().join(".credentials.json")).ok()?;
        let v: Value = serde_json::from_str(&raw).ok()?;
        v["claudeAiOauth"]["accessToken"].as_str().map(String::from)
    })
}

type ApiResult = Result<Json<Value>, (StatusCode, String)>;

fn err(e: impl std::fmt::Display) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

/// `claude auth status` liefert JSON (loggedIn, email, authMethod, …)
pub async fn status(State(app): State<App>) -> ApiResult {
    let out = command(&app.cfg).args(["auth", "status"]).stdin(Stdio::null()).output().await.map_err(|e| {
        err(format!("Claude-CLI nicht gefunden ({}): {e}", app.cfg.claude_bin))
    })?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut v: Value = serde_json::from_str(text.trim()).unwrap_or_else(|_| json!({"loggedIn": false, "raw": text.trim()}));
    v["tokenLogin"] = json!(pasted_token(&app.cfg).is_some());
    // nur das Nötige an den Browser
    let keep = ["loggedIn", "email", "authMethod", "subscriptionType", "loginExpiresAt", "tokenLogin", "orgName"];
    let obj: serde_json::Map<String, Value> =
        v.as_object().map(|o| o.iter().filter(|(k, _)| keep.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    Ok(Json(Value::Object(obj)))
}

pub async fn logout(State(app): State<App>) -> ApiResult {
    let _ = std::fs::remove_file(app.cfg.token_file());
    command(&app.cfg).env_remove("CLAUDE_CODE_OAUTH_TOKEN").args(["auth", "logout"]).stdin(Stdio::null()).output().await.map_err(err)?;
    *app.models.lock().await = ModelCache::default();
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct TokenBody {
    token: String,
}

/// Alternative zum Browser-Login: Token aus `claude setup-token` (läuft 1 Jahr)
pub async fn set_token(State(app): State<App>, Json(body): Json<TokenBody>) -> ApiResult {
    let t = body.token.trim();
    if !t.starts_with("sk-ant-") {
        return Err((StatusCode::BAD_REQUEST, "Das sieht nicht nach einem Token aus `claude setup-token` aus (sk-ant-…)".into()));
    }
    std::fs::write(app.cfg.token_file(), t).map_err(err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(app.cfg.token_file(), std::fs::Permissions::from_mode(0o600));
    }
    Ok(Json(json!({"ok": true})))
}

#[derive(Serialize, Clone)]
pub struct Model {
    id: String,
    name: String,
}

#[derive(Default)]
pub struct ModelCache {
    at: Option<Instant>,
    models: Vec<Model>,
}

/// Alle Modelle, die der Login nutzen darf – aus Anthropics /v1/models, 6 h zwischengespeichert
pub async fn models(State(app): State<App>) -> Json<Value> {
    let mut cache = app.models.lock().await;
    let fresh = cache.at.is_some_and(|t| t.elapsed() < MODELS_MAX_AGE);
    if !fresh {
        if let Some(found) = fetch_models(&app.cfg).await {
            cache.models = found;
            cache.at = Some(Instant::now());
        }
    }
    let models = if cache.models.is_empty() {
        FALLBACK_MODELS.iter().map(|(id, name)| Model { id: id.to_string(), name: name.to_string() }).collect()
    } else {
        cache.models.clone()
    };
    Json(json!({"models": models, "default": app.cfg.default_model}))
}

async fn fetch_models(cfg: &Config) -> Option<Vec<Model>> {
    let token = access_token(cfg)?;
    let r = reqwest::Client::new()
        .get("https://api.anthropic.com/v1/models?limit=100")
        .bearer_auth(token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("anthropic-version", "2023-06-01")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?;
    if !r.status().is_success() {
        tracing::warn!("Modell-Liste: HTTP {}", r.status());
        return None;
    }
    let v: Value = r.json().await.ok()?;
    let models: Vec<Model> = v["data"]
        .as_array()?
        .iter()
        .filter_map(|m| {
            let id = m["id"].as_str()?.to_string();
            Some(Model { name: m["display_name"].as_str().unwrap_or(&id).to_string(), id })
        })
        .collect();
    (!models.is_empty()).then_some(models)
}
