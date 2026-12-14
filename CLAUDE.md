# tiktokrich – Hinweise für Coding-Agents

- Backend: Rust (axum 0.8, tokio). Module in `src/`: `login.rs` (PTY mit `claude auth login`), `chat.rs` (CLI-Lauf
  mit stream-json → SSE), `claude.rs` (Status/Logout/Token/Modelle), `store.rs` (Chats als JSON), `auth.rs` (APP_PASSWORD),
  `files.rs` (Chat-Ordner mit Skill-Links, neue Medien finden, Dateien mit Range ausliefern).
- Videos: Animation-Skills liegen im Image unter `/opt/animation-skills` (SKILLS_DIR), Setup läuft im Dockerfile
  inkl. Probe-Render. Chats laufen mit Tools in `/data/work/<chat-id>`.
- Frontend: `web/` (Vanilla HTML/CSS/JS, kein Build), per `include_str!` eingebettet → nach Änderungen neu bauen.
- Claude immer über die CLI aufrufen (`claude::command` setzt CLAUDE_CONFIG_DIR usw.), nie API-Key.
- Texte und Kommentare auf Deutsch.
- Prüfen: `cargo build` ohne Warnungen; Oberfläche im Browser testen.
