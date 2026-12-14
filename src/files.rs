//! Chat-Ordner: Skills verlinken, neue Videos/Bilder finden und an die Seite ausliefern.

use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use axum::body::Body;
use axum::extract::{Path as UrlPath, Query, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::config::Config;
use crate::App;

/// Endungen, die die Seite anzeigt (alles andere bleibt im Ordner)
const MEDIA: &[&str] = &["mp4", "webm", "mov", "gif", "png", "jpg", "jpeg", "webp", "mp3", "wav", "m4a"];

/// Ordner, die nur Zwischenstände enthalten
fn skip_dir(name: &str) -> bool {
    name.starts_with('.') || name == "node_modules" || name.ends_with(".snaps") || name == "seg" || name == "stills"
}

/// Chat-Ordner anlegen und die Skills unter `.claude/skills/<name>` verlinken (Projekt-Skills der CLI)
pub fn prepare(cfg: &Config, id: &str) -> std::io::Result<PathBuf> {
    let dir = cfg.chat_dir(id);
    let skills = dir.join(".claude").join("skills");
    std::fs::create_dir_all(&skills)?;
    if let Some(src) = &cfg.skills_dir {
        for e in std::fs::read_dir(src.join("skills"))?.flatten() {
            let link = skills.join(e.file_name());
            if e.path().join("SKILL.md").is_file() && std::fs::symlink_metadata(&link).is_err() {
                std::os::unix::fs::symlink(e.path(), &link)?;
            }
        }
    }
    Ok(dir)
}

/// Medien-Dateien, die seit `since` geschrieben wurden, relativ zum Chat-Ordner, älteste zuerst
pub fn changed_since(dir: &Path, since: SystemTime) -> Vec<String> {
    let mut found: Vec<(SystemTime, String)> = vec![];
    walk(dir, dir, 0, since, &mut found);
    found.sort();
    found.into_iter().map(|(_, p)| p).take(40).collect()
}

fn walk(root: &Path, dir: &Path, depth: usize, since: SystemTime, out: &mut Vec<(SystemTime, String)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth < 4 && !skip_dir(&name) {
                walk(root, &e.path(), depth + 1, since, out);
            }
            continue;
        }
        if !ft.is_file() || !is_media(&name) {
            continue;
        }
        let Ok(m) = e.metadata().and_then(|m| m.modified()) else { continue };
        if m >= since {
            if let Ok(rel) = e.path().strip_prefix(root) {
                out.push((m, rel.to_string_lossy().to_string()));
            }
        }
    }
}

fn is_media(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| MEDIA.contains(&ext.to_ascii_lowercase().as_str()))
}

#[derive(Deserialize)]
pub struct FileQuery {
    #[serde(default)]
    dl: Option<String>,
}

/// GET /api/chats/{id}/files/{*path} – mit Range (Spulen im Video), `?dl=1` lädt herunter
pub async fn serve(
    State(app): State<App>,
    UrlPath((id, path)): UrlPath<(String, String)>,
    Query(q): Query<FileQuery>,
    req: Request,
) -> Response {
    if app.store.get(&id).is_none() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let rel = Path::new(&path);
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) || !is_media(&path) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let base = app.cfg.chat_dir(&id);
    // Symlinks dürfen nicht aus dem Chat-Ordner herausführen
    let (Ok(base), Ok(file)) = (base.canonicalize(), base.join(rel).canonicalize()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !file.starts_with(&base) || !file.is_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let name = file.file_name().map(|n| n.to_string_lossy().replace(['"', '\\'], "_")).unwrap_or_default();
    let mut res = match ServeFile::new(&file).oneshot(req).await {
        Ok(r) => r.map(Body::new),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let disp = if q.dl.is_some() { "attachment" } else { "inline" };
    let v = HeaderValue::from_str(&format!("{disp}; filename=\"{name}\"")).unwrap_or(HeaderValue::from_static(disp));
    res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    res
}
