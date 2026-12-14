use std::path::PathBuf;

const DEFAULT_PROMPT: &str = "Du bist Claude in tiktokrich, einem Web-Studio für kurze Hochkant-Videos (Reels/TikToks). \
Du hast eine Shell (Bash) und Dateizugriff im aktuellen Ordner; ffmpeg, Node, Python und Chromium sind installiert. \
Für Videos nimmst du die Animation-Skills (z. B. ps2, sims, roblox, anthropic, vox, low-poly, minecraft, kurzgesagt, \
dan-koe, stick-figure, zach-3d-films, map-route, breakdown, graph, minimalistic-graphics): Lade den passenden Skill \
und befolge ihn. Schreibt der Nutzer /name, ist dieser Skill gemeint. Alle Dateien legst du im aktuellen Ordner ab. \
Fertige Videos (mp4) und Bilder aus dem Ordner zeigt die Seite automatisch unter deiner Antwort an, mit Download; \
nenne nur den Dateinamen, keine langen Pfade. Arbeite ohne Rückfragen durch, wenn die Idee klar genug ist, und \
frag nur nach, wenn echte Angaben fehlen (z. B. echte Zahlen bei graph). \
Ist die Umgebungsvariable ELEVENLABS_API_KEY gesetzt, nimmst du für Sprecherstimmen ElevenLabs statt der lokalen Stimme: \
Stimmen per GET https://api.elevenlabs.io/v1/voices (Header xi-api-key), Sprache per POST \
https://api.elevenlabs.io/v1/text-to-speech/<voice_id> mit {\"text\", \"model_id\": \"eleven_multilingual_v2\"} als mp3; \
den Key nie ausgeben oder in Dateien schreiben. Wortzeiten für Untertitel holst du wie im Skill aus der fertigen Audiodatei. Antworte in der Sprache des Nutzers, kurz, mit Markdown.";

pub struct Config {
    pub port: u16,
    /// Volume: Claude-Login (claude/), Chats (chats/), Arbeitsordner der CLI (work/)
    pub data_dir: PathBuf,
    pub claude_bin: String,
    /// optionales Passwort für die Seite (leer = kein Schutz, dann z. B. Cloudflare Access davor)
    pub password: Option<String>,
    pub default_model: String,
    pub system_prompt: String,
    pub run_timeout_s: u64,
    /// Ordner der Animation-Skills (Repo claude-animation-skills); leer = keine Skills
    pub skills_dir: Option<PathBuf>,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let cfg = Config {
            port: var("PORT").and_then(|p| p.parse().ok()).unwrap_or(8080),
            data_dir: PathBuf::from(var("DATA_DIR").unwrap_or_else(|| "/data".into())),
            claude_bin: var("CLAUDE_BIN").unwrap_or_else(|| "claude".into()),
            password: var("APP_PASSWORD"),
            default_model: var("DEFAULT_MODEL").unwrap_or_else(|| "sonnet".into()),
            system_prompt: var("SYSTEM_PROMPT").unwrap_or_else(|| DEFAULT_PROMPT.into()),
            run_timeout_s: var("RUN_TIMEOUT_S").and_then(|p| p.parse().ok()).unwrap_or(1800),
            skills_dir: var("SKILLS_DIR").map(PathBuf::from).filter(|p| p.join("skills").is_dir()),
        };
        for d in [cfg.claude_dir(1), cfg.claude_dir(2), cfg.work_dir(), cfg.data_dir.join("chats"), cfg.runs_dir()] {
            std::fs::create_dir_all(d)?;
        }
        Ok(cfg)
    }

    /// CLAUDE_CONFIG_DIR: hier speichert die CLI Login (.credentials.json) und Sessions
    /// Konto 1 liegt wie bisher in `claude/`, Konto 2 in `claude2/` (eigene Sessions, deshalb ist ein Chat an ein Konto gebunden)
    pub fn claude_dir(&self, acc: u8) -> PathBuf {
        self.data_dir.join(if acc == 2 { "claude2" } else { "claude" })
    }

    /// fester Arbeitsordner: die CLI legt Sessions pro Ordner ab, --resume braucht denselben
    pub fn work_dir(&self) -> PathBuf {
        self.data_dir.join("work")
    }

    /// eigener Ordner pro Chat: dort legt Claude Specs und Videos ab, die CLI ihre Session
    pub fn chat_dir(&self, id: &str) -> PathBuf {
        self.work_dir().join(id)
    }

    /// Token aus `claude setup-token` (Alternative zum Browser-Login)
    /// Marker laufender Antworten: bleibt ein Marker nach einem Neustart liegen, wurde der Lauf unterbrochen
    pub fn runs_dir(&self) -> PathBuf {
        self.data_dir.join("runs")
    }

    /// ElevenLabs-API-Key (über die Seite gespeichert)
    pub fn eleven_file(&self) -> PathBuf {
        self.data_dir.join("elevenlabs_key")
    }

    pub fn token_file(&self, acc: u8) -> PathBuf {
        self.data_dir.join(if acc == 2 { "oauth_token2" } else { "oauth_token" })
    }
}
