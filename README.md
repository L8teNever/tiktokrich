# tiktokrich

Web-Studio für kurze Hochkant-Videos (Reels/TikToks) mit Claude in einem Docker-Container. Das **Backend ist komplett Rust** (axum), Claude läuft über die
**Claude-Code-CLI** im Container, also über dein Claude-Abo statt einen API-Key (gleiches Prinzip wie in IDA-PA).

* **Anmelden:** Auf der Seite „Anmeldung starten“. Im Hintergrund läuft `claude auth login` in einem echten Terminal (PTY).
  Die Seite zeigt den Link zu claude.ai, du meldest dich an und fügst den Code ein. Die CLI speichert den Login
  inkl. automatischer Erneuerung im Volume. Alternativ geht ein Token aus `claude setup-token`.
* **Chatten:** Pro Nachricht startet `claude -p --output-format stream-json`, die Antwort wird live gestreamt.
  Der Verlauf läuft über `--resume <session>`. Keine MCPs, kurzer System-Prompt statt des langen Claude-Code-Prompts.
* **Videos:** Die [Animation-Skills](https://github.com/artemnovitckii/claude-animation-skills) sind fest im Image
  installiert, mit ffmpeg, HyperFrames, Playwright-Chromium, three.js, GSAP und der lokalen Stimme (Kokoro + Parakeet).
  Jeder Chat hat einen eigenen Ordner (`/data/work/<chat>`) mit den Skills unter `.claude/skills`. Claude darf dort
  Shell und Dateien nutzen (`Bash, Read, Write, Edit, Glob, Grep, Skill, TodoWrite`) und rendert die Videos.
  Neue mp4/Bilder erscheinen direkt unter der Antwort, zum Abspielen und Herunterladen
  (`/api/chats/<id>/files/<pfad>`, `?dl=1` = Download). Auf der Startseite wählst du den Stil (`/ps2`, `/sims` …).
  Stand der Skills: Build-Argument `SKILLS_REF`, Stimme abschalten mit `SKILLS_VOICE=0` (spart ~1 GB).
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
| `SYSTEM_PROMPT` | Video-Studio-Prompt | ersetzt den (langen) Claude-Code-System-Prompt |
| `RUN_TIMEOUT_S` | `1800` | maximale Dauer einer Antwort |
| `PORT` / `DATA_DIR` | `8080` / `/data` | |

Im Volume `/data`: `claude/` (Login + Sessions der CLI), `chats/` (Chats als JSON), `work/` (Arbeitsordner der CLI).

Ein Push auf `main` baut das Image `ghcr.io/l8tenever/tiktokrich:latest` (GitHub Actions).

## Entwickeln

```bash
cargo run          # braucht die `claude`-CLI im PATH; DATA_DIR=./data für lokal
```

Die Web-Seite (`web/`) ist ohne Build-Schritt und wird ins Binary eingebettet.
