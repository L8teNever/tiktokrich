//! Chatten: pro Nachricht startet `claude -p --output-format stream-json` (Abo-Login, kein API-Key).
//! Jeder Chat hat einen eigenen Ordner mit den Animation-Skills; Claude darf dort Shell und Dateien
//! nutzen (Videos rendern), aber keine MCPs und keine fremden Einstellungen. Der Verlauf läuft über
//! `--resume <session_id>`, die CLI muss also nicht jedes Mal den ganzen Chat geschickt bekommen.
//! Die Antwort kommt als Server-Sent-Events Stück für Stück an die Seite.

use std::convert::Infallible;
use std::process::Stdio;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::Json;
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use tokio_stream::wrappers::ReceiverStream;
use tokio_stream::{Stream, StreamExt};

use crate::store::{now, Chat, Message};
use crate::{claude, files, App};

type ApiErr = (StatusCode, String);

fn not_found() -> ApiErr {
    (StatusCode::NOT_FOUND, "Chat nicht gefunden".into())
}

fn valid_model(m: &str) -> bool {
    Regex::new(r"^[\w.\-\[\]]{1,80}$").unwrap().is_match(m)
}

pub async fn list(State(app): State<App>) -> Json<Value> {
    Json(json!(app.store.list()))
}

#[derive(Deserialize, Default)]
pub struct CreateBody {
    model: Option<String>,
    account: Option<u8>,
}

pub async fn create(State(app): State<App>, body: Option<Json<CreateBody>>) -> Result<Json<Chat>, ApiErr> {
    let (model, account) = body.map(|b| (b.0.model, b.0.account)).unwrap_or_default();
    let model = model.filter(|m| valid_model(m)).unwrap_or_else(|| app.cfg.default_model.clone());
    let account = if account == Some(2) { 2 } else { 1 };
    let t = now();
    let chat = Chat {
        id: uuid::Uuid::new_v4().to_string(),
        title: "Neuer Chat".into(),
        model,
        session_id: None,
        account,
        created: t,
        updated: t,
        messages: vec![],
    };
    app.store.save(&chat).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(chat))
}

pub async fn get(State(app): State<App>, Path(id): Path<String>) -> Result<Json<Value>, ApiErr> {
    let chat = app.store.get(&id).ok_or_else(not_found)?;
    let running = app.runs.lock().unwrap().contains_key(&id);
    let mut v = json!(chat);
    v["running"] = json!(running);
    if running {
        if let Some(p) = app.progress.lock().unwrap().get(&id) {
            v["progress"] = p.clone();
        }
    }
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct RenameBody {
    title: Option<String>,
    model: Option<String>,
    account: Option<u8>,
}

pub async fn rename(State(app): State<App>, Path(id): Path<String>, Json(body): Json<RenameBody>) -> Result<Json<Chat>, ApiErr> {
    let mut chat = app.store.get(&id).ok_or_else(not_found)?;
    if let Some(t) = body.title.map(|t| t.trim().chars().take(120).collect::<String>()).filter(|t| !t.is_empty()) {
        chat.title = t;
    }
    if let Some(m) = body.model.filter(|m| valid_model(m)) {
        chat.model = m;
    }
    // das Konto lässt sich nur wechseln, solange noch nichts geschrieben wurde (die Session hängt am Konto)
    if let Some(a @ (1 | 2)) = body.account {
        if chat.messages.is_empty() && chat.session_id.is_none() {
            chat.account = a;
        }
    }
    app.store.save(&chat).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(chat))
}

pub async fn delete(State(app): State<App>, Path(id): Path<String>) -> Json<Value> {
    if let Some(stop) = app.runs.lock().unwrap().remove(&id) {
        let _ = stop.send(());
    }
    let ok = app.store.delete(&id);
    if ok {
        let _ = std::fs::remove_dir_all(app.cfg.chat_dir(&id));
    }
    Json(json!({"ok": ok}))
}

pub async fn stop(State(app): State<App>, Path(id): Path<String>) -> Json<Value> {
    let stop = app.runs.lock().unwrap().remove(&id);
    let found = stop.map(|s| s.send(()).is_ok()).unwrap_or(false);
    Json(json!({"ok": found}))
}

#[derive(Deserialize)]
pub struct SendBody {
    text: String,
    model: Option<String>,
}

pub async fn send(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(body): Json<SendBody>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiErr> {
    let text = body.text.trim().to_string();
    if text.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Leere Nachricht".into()));
    }
    let mut chat = app.store.get(&id).ok_or_else(not_found)?;
    let (stop_tx, stop_rx) = oneshot::channel();
    {
        let mut runs = app.runs.lock().unwrap();
        if runs.contains_key(&id) {
            return Err((StatusCode::CONFLICT, "Claude antwortet in diesem Chat noch".into()));
        }
        runs.insert(id.clone(), stop_tx);
    }
    if let Some(m) = body.model.filter(|m| valid_model(m)) {
        if m != chat.model {
            chat.model = m;
        }
    }
    if chat.messages.is_empty() {
        let title: String = text.lines().next().unwrap_or("").chars().take(60).collect();
        chat.title = if title.is_empty() { "Neuer Chat".into() } else { title };
    }
    chat.messages.push(Message { role: "user".into(), text: text.clone(), ts: now(), model: None, error: false, files: vec![] });
    chat.updated = now();
    if let Err(e) = app.store.save(&chat) {
        app.runs.lock().unwrap().remove(&id);
        return Err((StatusCode::INTERNAL_SERVER_ERROR, e.to_string()));
    }

    let (tx, rx) = mpsc::channel::<Value>(512);
    tokio::spawn(run(app, chat, text, tx, stop_rx, None));
    let stream = ReceiverStream::new(rx).map(|v| Ok(Event::default().data(v.to_string())));
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

/// Ein CLI-Lauf: liest stream-json Zeile für Zeile, schickt Text-Stücke an die Seite und speichert am Ende.
/// Läuft weiter, auch wenn der Browser die Verbindung schließt (die Antwort landet dann trotzdem im Chat).
async fn run(app: App, mut chat: Chat, prompt: String, tx: mpsc::Sender<Value>, mut stop: oneshot::Receiver<()>, resumed: Option<u64>) {
    let id = chat.id.clone();
    let marker = app.cfg.runs_dir().join(format!("{id}.json"));
    if resumed.is_none() {
        let _ = std::fs::write(&marker, json!({"prompt": prompt, "started": now()}).to_string());
    }
    let model = chat.model.clone();

    let mut args: Vec<String> = [
        "-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages",
        "--model", &model,
        "--tools", "Bash,Read,Write,Edit,Glob,Grep,Skill,TodoWrite",
        "--permission-mode", "bypassPermissions",
        "--strict-mcp-config", "--setting-sources", "project",
        "--system-prompt", &app.cfg.system_prompt,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(sid) = chat.session_id.as_deref().filter(|s| s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) {
        args.extend(["--resume".into(), sid.into()]);
    }

    let mut answer = String::new();
    let mut error: Option<String> = None;
    let mut session_id = chat.session_id.clone();
    let mut stopped = false;
    let mut cost: Option<f64> = None;
    let started = match resumed {
        Some(ms) => std::time::UNIX_EPOCH + Duration::from_millis(ms),
        None => std::time::SystemTime::now(),
    };
    let mut steps = 0u32;
    let mut step = String::from(if resumed.is_some() { "setzt nach dem Update fort" } else { "startet" });
    app.progress.lock().unwrap().insert(id.clone(), json!({"started": resumed.unwrap_or_else(now), "steps": 0, "step": step, "text": ""}));

    let dir = match files::prepare(&app.cfg, &id) {
        Ok(d) => d,
        Err(e) => {
            tracing::error!("Chat-Ordner {id}: {e}");
            app.cfg.work_dir()
        }
    };
    let spawned = claude::command(&app.cfg, chat.account)
        .current_dir(&dir)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    match spawned {
        Err(e) => error = Some(format!("Claude-CLI nicht startbar: {e}")),
        Ok(mut child) => {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(prompt.as_bytes()).await;
                drop(stdin);
            }
            let mut stderr = child.stderr.take().unwrap();
            let err_task = tokio::spawn(async move {
                let mut s = String::new();
                let _ = stderr.read_to_string(&mut s).await;
                s
            });
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let timeout = tokio::time::sleep(Duration::from_secs(app.cfg.run_timeout_s));
            tokio::pin!(timeout);
            let mut got_result = false;
            loop {
                tokio::select! {
                    line = lines.next_line() => {
                        let Ok(Some(line)) = line else { break };
                        let Ok(ev) = serde_json::from_str::<Value>(&line) else { continue };
                        match ev["type"].as_str() {
                            Some("system") => {
                                if let Some(s) = ev["session_id"].as_str() {
                                    session_id = Some(s.into());
                                    // gleich merken: nach einem Neustart kann der Lauf damit fortgesetzt werden
                                    if chat.session_id != session_id {
                                        chat.session_id = session_id.clone();
                                        let _ = app.store.save(&chat);
                                    }
                                }
                            }
                            Some("stream_event") => {
                                let e = &ev["event"];
                                // neue Runde nach einem Werkzeug: Absatz, damit der Text nicht zusammenklebt
                                if e["type"] == "message_start" && !answer.is_empty() && !answer.ends_with("\n\n") {
                                    answer.push_str("\n\n");
                                    push(&tx, json!({"t": "text", "d": "\n\n"})).await;
                                }
                                let d = &e["delta"];
                                if d["type"] == "text_delta" {
                                    if let Some(t) = d["text"].as_str() {
                                        answer.push_str(t);
                                        push(&tx, json!({"t": "text", "d": t})).await;
                                    }
                                }
                            }
                            // fertige Assistent-Nachricht: Werkzeug-Aufrufe mit Details (Befehl, Datei, Skill)
                            Some("assistant") => {
                                for c in ev["message"]["content"].as_array().into_iter().flatten() {
                                    if c["type"] != "tool_use" { continue; }
                                    steps += 1;
                                    let name = c["name"].as_str().unwrap_or("Werkzeug");
                                    step = tool_info(name, &c["input"]);
                                    push(&tx, json!({"t": "tool", "name": name, "info": step, "steps": steps})).await;
                                }
                                if let Some(p) = app.progress.lock().unwrap().get_mut(&id) {
                                    p["steps"] = json!(steps);
                                    p["step"] = json!(step);
                                    p["text"] = json!(answer);
                                }
                            }
                            Some("user") => {
                                // Werkzeug fertig, Claude denkt weiter
                                if let Some(p) = app.progress.lock().unwrap().get_mut(&id) {
                                    p["step"] = json!(format!("{step} ✓"));
                                }
                            }
                            Some("result") => {
                                got_result = true;
                                if let Some(s) = ev["session_id"].as_str() {
                                    session_id = Some(s.into());
                                    // gleich merken: nach einem Neustart kann der Lauf damit fortgesetzt werden
                                    if chat.session_id != session_id {
                                        chat.session_id = session_id.clone();
                                        let _ = app.store.save(&chat);
                                    }
                                }
                                cost = ev["total_cost_usd"].as_f64();
                                if ev["is_error"].as_bool() == Some(true) {
                                    error = Some(ev["result"].as_str().unwrap_or("Fehler der Claude-CLI").to_string());
                                } else if answer.trim().is_empty() {
                                    answer = ev["result"].as_str().unwrap_or("").to_string();
                                    push(&tx, json!({"t": "text", "d": answer})).await;
                                }
                            }
                            _ => {}
                        }
                    }
                    _ = &mut stop => { stopped = true; let _ = child.start_kill(); break; }
                    _ = &mut timeout => {
                        error = Some(format!("Abgebrochen: länger als {} s", app.cfg.run_timeout_s));
                        let _ = child.start_kill();
                        break;
                    }
                }
            }
            let status = child.wait().await;
            let err_text = err_task.await.unwrap_or_default();
            if !got_result && !stopped && error.is_none() {
                let code = status.ok().and_then(|s| s.code()).unwrap_or(-1);
                let msg = err_text.trim();
                error = Some(if msg.is_empty() { format!("Claude-CLI beendet ohne Antwort (Code {code})") } else { msg.chars().take(800).collect() });
            }
        }
    }

    // Session weg (z. B. Login gewechselt)? Dann beim nächsten Mal frisch starten.
    if error.as_deref().is_some_and(|e| e.contains("No conversation found")) {
        session_id = None;
    }
    chat.session_id = session_id;
    let new_files = files::changed_since(&dir, started);
    if !new_files.is_empty() {
        push(&tx, json!({"t": "files", "d": new_files})).await;
    }
    if !answer.is_empty() || error.is_some() || !new_files.is_empty() {
        let mut text = answer.clone();
        if stopped {
            text.push_str("\n\n_(abgebrochen)_");
        }
        if let Some(e) = &error {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(e);
        }
        chat.messages.push(Message { role: "assistant".into(), text, ts: now(), model: Some(model), error: error.is_some(), files: new_files });
    }
    chat.updated = now();
    // Titel/Modell könnten inzwischen umbenannt worden sein: die übernehmen
    if let Some(cur) = app.store.get(&id) {
        chat.title = cur.title;
    } else {
        app.runs.lock().unwrap().remove(&id);
        app.progress.lock().unwrap().remove(&id);
        let _ = std::fs::remove_file(&marker);
        return; // Chat wurde gelöscht
    }
    if let Err(e) = app.store.save(&chat) {
        tracing::error!("Chat {id} nicht gespeichert: {e}");
    }
    app.runs.lock().unwrap().remove(&id);
    app.progress.lock().unwrap().remove(&id);
    let _ = std::fs::remove_file(&marker);
    push(&tx, json!({"t": "done", "ok": error.is_none(), "error": error, "stopped": stopped, "cost": cost})).await;
}

/// kurze Beschreibung eines Werkzeug-Aufrufs für die Fortschrittsanzeige
fn tool_info(name: &str, input: &Value) -> String {
    let s = |k: &str| input[k].as_str().unwrap_or("").trim().to_string();
    let file = |k: &str| s(k).rsplit('/').next().unwrap_or("").to_string();
    let (label, detail) = match name {
        "Bash" => ("Shell", if s("description").is_empty() { s("command") } else { s("description") }),
        "Read" => ("Liest", file("file_path")),
        "Write" => ("Schreibt", file("file_path")),
        "Edit" => ("Ändert", file("file_path")),
        "Glob" | "Grep" => ("Sucht", s("pattern")),
        "Skill" => ("Lädt Skill", s("skill")),
        "TodoWrite" => (
            "Plan",
            input["todos"]
                .as_array()
                .and_then(|t| t.iter().find(|x| x["status"] == "in_progress"))
                .and_then(|x| x["activeForm"].as_str().or(x["content"].as_str()))
                .unwrap_or("")
                .to_string(),
        ),
        other => (other, String::new()),
    };
    let detail: String = detail.lines().next().unwrap_or("").chars().take(90).collect();
    if detail.is_empty() { label.to_string() } else { format!("{label}: {detail}") }
}

/// an die Seite schicken; ist der Browser weg, läuft der Lauf trotzdem zu Ende
async fn push(tx: &mpsc::Sender<Value>, v: Value) {
    let _ = tx.send(v).await;
}

/// Nach einem Neustart (z. B. Update): unterbrochene Antworten dort fortsetzen, wo sie aufgehört haben
pub fn resume_interrupted(app: &App) {
    let Ok(dir) = std::fs::read_dir(app.cfg.runs_dir()) else { return };
    for e in dir.flatten() {
        let path = e.path();
        let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        let marker: Value = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let Some(chat) = app.store.get(&id) else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        let (stop_tx, stop_rx) = oneshot::channel();
        app.runs.lock().unwrap().insert(id.clone(), stop_tx);
        // mit Session: weitermachen; ohne (Neustart ganz am Anfang): die ursprüngliche Anfrage nochmal
        let prompt = if chat.session_id.is_some() {
            "Der Server wurde neu gestartet (Update) und hat deine Arbeit unterbrochen. Mach genau da weiter, wo du aufgehört hast, \
             und führe die Aufgabe zu Ende. Schon fertige Dateien im Ordner kannst du weiterverwenden."
                .to_string()
        } else {
            marker["prompt"].as_str().unwrap_or("Mach weiter.").to_string()
        };
        let started = marker["started"].as_u64().unwrap_or_else(now);
        tracing::info!("Setze unterbrochenen Lauf fort: Chat {id}");
        let (tx, _rx) = mpsc::channel::<Value>(512);
        tokio::spawn(run(app.clone(), chat, prompt, tx, stop_rx, Some(started)));
    }
}
