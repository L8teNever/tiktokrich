//! Alles rund um die Claude-Code-CLI: Umgebung, Login-Status, Abmelden, Token, Modell-Liste.

use std::process::Stdio;
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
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
pub fn command(cfg: &Config, acc: u8) -> Command {
    let mut c = Command::new(&cfg.claude_bin);
    c.current_dir(cfg.work_dir())
        .env("CLAUDE_CONFIG_DIR", cfg.claude_dir(acc))
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1")
        .env("CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS", "1")
        .env_remove("ANTHROPIC_API_KEY")
        .kill_on_drop(true);
    if let Some(k) = eleven_key(cfg) {
        c.env("ELEVENLABS_API_KEY", k);
    }
    match pasted_token(cfg, acc) {
        Some(t) => c.env("CLAUDE_CODE_OAUTH_TOKEN", t),
        None => c.env_remove("CLAUDE_CODE_OAUTH_TOKEN"),
    };
    c
}

/// ElevenLabs-Key: Datei vom Volume, sonst Umgebungsvariable
pub fn eleven_key(cfg: &Config) -> Option<String> {
    std::fs::read_to_string(cfg.eleven_file())
        .ok()
        .or_else(|| std::env::var("ELEVENLABS_API_KEY").ok())
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

fn pasted_token(cfg: &Config, acc: u8) -> Option<String> {
    std::fs::read_to_string(cfg.token_file(acc)).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// Access-Token des Logins (für die Modell-Liste); die CLI erneuert ihn selbst, wenn sie läuft
fn access_token(cfg: &Config, acc: u8) -> Option<String> {
    pasted_token(cfg, acc).or_else(|| {
        let raw = std::fs::read_to_string(cfg.claude_dir(acc).join(".credentials.json")).ok()?;
        let v: Value = serde_json::from_str(&raw).ok()?;
        v["claudeAiOauth"]["accessToken"].as_str().map(String::from)
    })
}

type ApiResult = Result<Json<Value>, (StatusCode, String)>;

fn err(e: impl std::fmt::Display) -> (StatusCode, String) {
    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

#[derive(Deserialize, Default)]
pub struct AccQuery {
    #[serde(default)]
    account: u8,
}

fn acc_of(q: &AccQuery) -> u8 {
    if q.account == 2 { 2 } else { 1 }
}

/// `claude auth status` liefert JSON (loggedIn, email, authMethod, …) – nur das Nötige geht an den Browser
async fn account_status(cfg: &Config, acc: u8) -> Result<Value, String> {
    let out = command(cfg, acc)
        .args(["auth", "status"])
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("Claude-CLI nicht gefunden ({}): {e}", cfg.claude_bin))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut v: Value = serde_json::from_str(text.trim()).unwrap_or_else(|_| json!({"loggedIn": false, "raw": text.trim()}));
    v["tokenLogin"] = json!(pasted_token(cfg, acc).is_some());
    let keep = ["loggedIn", "email", "authMethod", "subscriptionType", "loginExpiresAt", "tokenLogin", "orgName"];
    let mut obj: serde_json::Map<String, Value> =
        v.as_object().map(|o| o.iter().filter(|(k, _)| keep.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    obj.insert("id".into(), json!(acc));
    Ok(Value::Object(obj))
}

/// Beide Konten mit Login-Status und Limits (5-Stunden- und Wochenlimit)
pub async fn accounts(State(app): State<App>) -> ApiResult {
    let (a, b) = tokio::join!(account_status(&app.cfg, 1), account_status(&app.cfg, 2));
    let mut list = vec![a.map_err(err)?, b.map_err(err)?];
    for acc in list.iter_mut() {
        if acc["loggedIn"] == true {
            let id = acc["id"].as_u64().unwrap_or(1) as u8;
            acc["usage"] = usage(&app, id).await;
        }
    }
    Ok(Json(json!({"accounts": list})))
}

pub async fn status(State(app): State<App>, Query(q): Query<AccQuery>) -> ApiResult {
    account_status(&app.cfg, acc_of(&q)).await.map(Json).map_err(err)
}

pub async fn logout(State(app): State<App>, Query(q): Query<AccQuery>) -> ApiResult {
    let acc = acc_of(&q);
    let _ = std::fs::remove_file(app.cfg.token_file(acc));
    command(&app.cfg, acc).env_remove("CLAUDE_CODE_OAUTH_TOKEN").args(["auth", "logout"]).stdin(Stdio::null()).output().await.map_err(err)?;
    app.usage.lock().await.remove(&acc);
    *app.models.lock().await = ModelCache::default();
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct TokenBody {
    token: String,
    #[serde(default)]
    account: u8,
}

/// Alternative zum Browser-Login: Token aus `claude setup-token` (läuft 1 Jahr)
pub async fn set_token(State(app): State<App>, Json(body): Json<TokenBody>) -> ApiResult {
    let t = body.token.trim();
    let acc = if body.account == 2 { 2 } else { 1 };
    if !t.starts_with("sk-ant-") {
        return Err((StatusCode::BAD_REQUEST, "Das sieht nicht nach einem Token aus `claude setup-token` aus (sk-ant-…)".into()));
    }
    std::fs::write(app.cfg.token_file(acc), t).map_err(err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(app.cfg.token_file(acc), std::fs::Permissions::from_mode(0o600));
    }
    Ok(Json(json!({"ok": true})))
}

const USAGE_MAX_AGE: Duration = Duration::from_secs(60);

/// Limits eines Kontos aus Anthropics OAuth-Endpunkt, 60 s zwischengespeichert (der Endpunkt drosselt schnell).
/// Ergebnis: {"windows": [{"key","label","percent","resets_at"}]} oder {"error": "…"}
async fn usage(app: &App, acc: u8) -> Value {
    {
        let c = app.usage.lock().await;
        if let Some((at, v)) = c.get(&acc) {
            if at.elapsed() < USAGE_MAX_AGE {
                return v.clone();
            }
        }
    }
    let mut res = fetch_usage(&app.cfg, acc).await;
    if matches!(res, Err(401)) {
        // Token abgelaufen: ein CLI-Aufruf erneuert ihn, dann nochmal
        let _ = command(&app.cfg, acc).args(["auth", "status"]).stdin(Stdio::null()).output().await;
        res = fetch_usage(&app.cfg, acc).await;
    }
    let mut c = app.usage.lock().await;
    let v = match res {
        Ok(v) => v,
        Err(code) => match c.get(&acc) {
            Some((_, old)) if old.get("windows").is_some() => old.clone(), // letzten guten Stand behalten
            _ => json!({"error": match code {
                0 => "Limits nicht abrufbar".to_string(),
                401 | 403 => "Limits gibt es nur bei Browser-Login (nicht bei Token)".to_string(),
                429 => "Limits gerade gedrosselt – gleich nochmal".to_string(),
                c => format!("Limits nicht abrufbar (HTTP {c})"),
            }}),
        },
    };
    c.insert(acc, (Instant::now(), v.clone()));
    v
}

/// Err(0) = Netzwerk/Format, sonst der HTTP-Status
async fn fetch_usage(cfg: &Config, acc: u8) -> Result<Value, u16> {
    let token = access_token(cfg, acc).ok_or(401u16)?;
    let r = reqwest::Client::new()
        .get("https://api.anthropic.com/api/oauth/usage")
        .bearer_auth(token)
        .header("anthropic-beta", "oauth-2025-04-20")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| 0u16)?;
    if !r.status().is_success() {
        tracing::warn!("Limits Konto {acc}: HTTP {}", r.status());
        return Err(r.status().as_u16());
    }
    let v: Value = r.json().await.map_err(|_| 0u16)?;
    let known = [
        ("five_hour", "5-Stunden-Limit"),
        ("seven_day", "Wochen-Limit"),
        ("seven_day_opus", "Wochen-Limit Opus"),
        ("seven_day_sonnet", "Wochen-Limit Sonnet"),
    ];
    let windows: Vec<Value> = known
        .iter()
        .filter_map(|(k, label)| {
            let w = v.get(*k)?;
            let percent = w["utilization"].as_f64()?;
            Some(json!({"key": k, "label": label, "percent": percent, "resets_at": w["resets_at"]}))
        })
        .collect();
    if windows.is_empty() { Err(0) } else { Ok(json!({"windows": windows})) }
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
    let token = access_token(cfg, 1).or_else(|| access_token(cfg, 2))?;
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

#[derive(Deserialize)]
pub struct ElevenBody {
    key: String,
}

/// Status des ElevenLabs-Abos: verbunden? Zeichen genutzt/Limit, Tarif
pub async fn eleven_status(State(app): State<App>) -> Json<Value> {
    let Some(key) = eleven_key(&app.cfg) else { return Json(json!({"connected": false})) };
    let r = reqwest::Client::new()
        .get("https://api.elevenlabs.io/v1/user/subscription")
        .header("xi-api-key", key)
        .timeout(Duration::from_secs(15))
        .send()
        .await;
    match r {
        Ok(r) if r.status().is_success() => {
            let v: Value = r.json().await.unwrap_or_default();
            Json(json!({
                "connected": true,
                "tier": v["tier"],
                "used": v["character_count"],
                "limit": v["character_limit"],
                "resets_at": v["next_character_count_reset_unix"],
            }))
        }
        Ok(r) => Json(json!({"connected": true, "error": format!("ElevenLabs: HTTP {} – Key prüfen", r.status().as_u16())})),
        Err(_) => Json(json!({"connected": true, "error": "ElevenLabs nicht erreichbar"})),
    }
}

pub async fn eleven_set(State(app): State<App>, Json(body): Json<ElevenBody>) -> ApiResult {
    let k = body.key.trim();
    if k.len() < 20 || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err((StatusCode::BAD_REQUEST, "Das sieht nicht nach einem ElevenLabs-Key aus".into()));
    }
    let ok = reqwest::Client::new()
        .get("https://api.elevenlabs.io/v1/user")
        .header("xi-api-key", k)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map(|r| r.status().as_u16());
    // 401 = Key falsch; 403/Rechte-Fehler (eingeschränkter Key ohne user_read) lassen wir durch
    if matches!(ok, Ok(401)) {
        return Err((StatusCode::BAD_REQUEST, "ElevenLabs lehnt den Key ab (401)".into()));
    }
    std::fs::write(app.cfg.eleven_file(), k).map_err(err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(app.cfg.eleven_file(), std::fs::Permissions::from_mode(0o600));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn eleven_delete(State(app): State<App>) -> Json<Value> {
    let _ = std::fs::remove_file(app.cfg.eleven_file());
    Json(json!({"ok": true}))
}
