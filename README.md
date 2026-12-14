# tiktokrich

Web-Chat mit Claude in einem Docker-Container. Das **Backend ist komplett Rust** (axum), Claude läuft über die
**Claude-Code-CLI** im Container, also über dein Claude-Abo statt einen API-Key (gleiches Prinzip wie in IDA-PA).

* **Anmelden:** Auf der Seite „Anmeldung starten“. Im Hintergrund läuft `claude auth login` in einem echten Terminal (PTY).
  Die Seite zeigt den Link zu claude.ai, du meldest dich an und fügst den Code ein. Die CLI speichert den Login
  inkl. automatischer Erneuerung im Volume. Alternativ geht ein Token aus `claude setup-token`.
* **Chatten:** Pro Nachricht startet `claude -p --output-format stream-json`, die Antwort wird live gestreamt.
  Der Verlauf läuft über `--resume <session>`. Keine Tools, keine MCPs, kurzer System-Prompt, das spart Tokens.
* **Modelle:** Auswahl oben rechts, die Liste kommt aus Anthropics `/v1/models` (mit deinem Login, 6 h Cache).
  Ohne Liste stehen die Aliase `opus`, `sonnet`, `haiku` zur Wahl.

## Starten

```bash
docker compose up -d --build      # Seite auf http://localhost:8080
```

| Variable | Standard | Bedeutung |
|---|---|---|
| `APP_PASSWORD` | leer | Passwort für die Seite. Leer = offen, dann unbedingt z. B. Cloudflare Access davor, sonst chattet jeder über dein Abo |
| `DEFAULT_MODEL` | `sonnet` | Modell für neue Chats |
| `SYSTEM_PROMPT` | kurzer Chat-Prompt | ersetzt den (langen) Claude-Code-System-Prompt |
| `RUN_TIMEOUT_S` | `900` | maximale Dauer einer Antwort |
| `PORT` / `DATA_DIR` | `8080` / `/data` | |

Im Volume `/data`: `claude/` (Login + Sessions der CLI), `chats/` (Chats als JSON), `work/` (Arbeitsordner der CLI).

Ein Push auf `main` baut das Image `ghcr.io/l8tenever/tiktokrich:latest` (GitHub Actions).

## Entwickeln

```bash
cargo run          # braucht die `claude`-CLI im PATH; DATA_DIR=./data für lokal
```

Die Web-Seite (`web/`) ist ohne Build-Schritt und wird ins Binary eingebettet.
