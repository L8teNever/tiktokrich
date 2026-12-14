use std::path::PathBuf;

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
            system_prompt: var("SYSTEM_PROMPT").unwrap_or_else(|| {
                "Du bist Claude, ein hilfreicher Assistent in einem Web-Chat. Antworte in der Sprache des Nutzers. \
                 Formatiere mit Markdown, wenn es hilft."
                    .into()
            }),
            run_timeout_s: var("RUN_TIMEOUT_S").and_then(|p| p.parse().ok()).unwrap_or(900),
        };
        for d in [cfg.claude_dir(), cfg.work_dir(), cfg.data_dir.join("chats")] {
            std::fs::create_dir_all(d)?;
        }
        Ok(cfg)
    }

    /// CLAUDE_CONFIG_DIR: hier speichert die CLI Login (.credentials.json) und Sessions
    pub fn claude_dir(&self) -> PathBuf {
        self.data_dir.join("claude")
    }

    /// fester Arbeitsordner: die CLI legt Sessions pro Ordner ab, --resume braucht denselben
    pub fn work_dir(&self) -> PathBuf {
        self.data_dir.join("work")
    }

    /// Token aus `claude setup-token` (Alternative zum Browser-Login)
    pub fn token_file(&self) -> PathBuf {
        self.data_dir.join("oauth_token")
    }
}
