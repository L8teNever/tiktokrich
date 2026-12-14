//! tiktokrich – Web-Chat mit Claude.
//! Das Backend ist komplett Rust (axum). Claude selbst läuft über die Claude-Code-CLI im Container:
//! Anmelden per `claude auth login` in einem Pseudo-Terminal (PTY), Chatten per `claude -p --output-format stream-json`.
//! So wird das Claude-Abo genutzt, kein API-Key nötig (gleiches Prinzip wie in IDA-PA).

mod auth;
mod chat;
mod claude;
mod config;
mod files;
mod login;
mod store;
mod web;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::routing::{get, post};
use axum::Router;
use tokio::sync::oneshot;

use crate::config::Config;

#[derive(Clone)]
pub struct App {
    pub cfg: Arc<Config>,
    pub store: store::Store,
    /// laufender Login-Prozess (`claude auth login` im PTY)
    pub login: Arc<Mutex<Option<login::Session>>>,
    /// laufende Antworten je Chat: Sender zum Abbrechen
    pub runs: Arc<Mutex<HashMap<String, oneshot::Sender<()>>>>,
    /// Fortschritt laufender Antworten (Start, Schritte, aktueller Schritt, Text bisher) – auch nach Neuladen sichtbar
    pub progress: Arc<Mutex<HashMap<String, serde_json::Value>>>,
    pub models: Arc<tokio::sync::Mutex<claude::ModelCache>>,
    /// Limits je Konto (60 s Cache)
    pub usage: Arc<tokio::sync::Mutex<HashMap<u8, (std::time::Instant, serde_json::Value)>>>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cfg = Config::from_env()?;
    let app = App {
        store: store::Store::new(cfg.data_dir.join("chats"))?,
        cfg: Arc::new(cfg),
        login: Default::default(),
        runs: Default::default(),
        progress: Default::default(),
        models: Default::default(),
        usage: Default::default(),
    };

    chat::resume_interrupted(&app);

    let api = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/session", get(auth::session).post(auth::unlock))
        .route("/auth/status", get(claude::status))
        .route("/accounts", get(claude::accounts))
        .route("/elevenlabs", get(claude::eleven_status).post(claude::eleven_set).delete(claude::eleven_delete))
        .route("/auth/login", get(login::state).post(login::start).delete(login::cancel))
        .route("/auth/login/input", post(login::input))
        .route("/auth/token", post(claude::set_token))
        .route("/auth/logout", post(claude::logout))
        .route("/models", get(claude::models))
        .route("/chats", get(chat::list).post(chat::create))
        .route("/chats/{id}", get(chat::get).patch(chat::rename).delete(chat::delete))
        .route("/chats/{id}/messages", post(chat::send))
        .route("/chats/{id}/stop", post(chat::stop))
        .route("/chats/{id}/files/{*path}", get(files::serve));

    let router = Router::new()
        .nest("/api", api)
        .merge(web::routes())
        .layer(axum::middleware::from_fn_with_state(app.clone(), auth::guard))
        .with_state(app.clone());

    let addr = format!("0.0.0.0:{}", app.cfg.port);
    tracing::info!("tiktokrich läuft auf http://{addr}");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
