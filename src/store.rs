//! Chats als JSON-Dateien im Volume (data/chats/<id>.json). Den eigentlichen Gesprächskontext hält die
//! CLI in ihrer Session (--resume <session_id>), hier steht nur, was die Seite anzeigt.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone)]
pub struct Message {
    pub role: String, // "user" | "assistant"
    pub text: String,
    pub ts: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub error: bool,
    /// Dateien, die Claude in diesem Lauf erzeugt hat (Videos, Bilder …), relativ zum Chat-Ordner
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

fn one() -> u8 {
    1
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub model: String,
    #[serde(default)]
    pub session_id: Option<String>,
    /// Claude-Konto (1 oder 2); die Session liegt im Ordner dieses Kontos
    #[serde(default = "one")]
    pub account: u8,
    pub created: u64,
    pub updated: u64,
    #[serde(default)]
    pub messages: Vec<Message>,
}

#[derive(Serialize)]
pub struct ChatInfo {
    id: String,
    title: String,
    model: String,
    account: u8,
    updated: u64,
    /// noch keine Nachricht: so ein Chat wird für „Neuer Chat“ wiederverwendet
    empty: bool,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl Store {
    pub fn new(dir: PathBuf) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        Ok(Store { dir, lock: Default::default() })
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        let ok = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        ok.then(|| self.dir.join(format!("{id}.json")))
    }

    pub fn get(&self, id: &str) -> Option<Chat> {
        let _g = self.lock.lock().unwrap();
        serde_json::from_str(&std::fs::read_to_string(self.path(id)?).ok()?).ok()
    }

    pub fn save(&self, chat: &Chat) -> anyhow::Result<()> {
        let _g = self.lock.lock().unwrap();
        let path = self.path(&chat.id).ok_or_else(|| anyhow::anyhow!("ungültige id"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(chat)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn delete(&self, id: &str) -> bool {
        let _g = self.lock.lock().unwrap();
        self.path(id).is_some_and(|p| std::fs::remove_file(p).is_ok())
    }

    pub fn list(&self) -> Vec<ChatInfo> {
        let _g = self.lock.lock().unwrap();
        let mut out: Vec<ChatInfo> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| serde_json::from_str::<Chat>(&std::fs::read_to_string(e.path()).ok()?).ok())
            .map(|c| ChatInfo { id: c.id, title: c.title, model: c.model, account: c.account, updated: c.updated, empty: c.messages.is_empty() })
            .collect();
        out.sort_by(|a, b| b.updated.cmp(&a.updated));
        out
    }
}
