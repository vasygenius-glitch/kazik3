use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use kazik_db::{user_manager::now_secs, Database};
use serde_json::{json, Value};
use tokio::sync::Mutex;

const SETTINGS_TTL: Duration = Duration::from_secs(30);

pub struct V2SettingsStore {
    cache: DashMap<i64, (Value, Instant)>,
    locks: DashMap<i64, Arc<Mutex<()>>>,
}

impl V2SettingsStore {
    pub fn new() -> Self {
        Self {
            cache: DashMap::new(),
            locks: DashMap::new(),
        }
    }

    pub fn switch_lock(&self, chat_id: i64) -> Arc<Mutex<()>> {
        self.locks
            .entry(chat_id)
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    async fn load(&self, db: &Arc<dyn Database>, chat_id: i64) -> Value {
        if let Some(entry) = self.cache.get(&chat_id) {
            if entry.1.elapsed() < SETTINGS_TTL {
                return entry.0.clone();
            }
        }
        let path = format!("bot_settings/economy_v2_{chat_id}");
        let val = match db.get_doc(&path).await {
            Ok(Some(v)) => v,
            _ => json!({}),
        };
        self.cache.insert(chat_id, (val.clone(), Instant::now()));
        val
    }

    pub async fn enabled(&self, db: &Arc<dyn Database>, chat_id: i64) -> bool {
        self.load(db, chat_id)
            .await
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }

    pub async fn announce_enabled(&self, db: &Arc<dyn Database>, chat_id: i64) -> bool {
        self.load(db, chat_id)
            .await
            .get("announce")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    async fn set_fields(
        &self,
        db: &Arc<dyn Database>,
        chat_id: i64,
        actor: i64,
        extra: Value,
    ) -> anyhow::Result<()> {
        let mut fields = extra.as_object().cloned().unwrap_or_default();
        fields.insert("changed_by".into(), json!(actor));
        fields.insert("changed_at".into(), json!(now_secs() as i64));
        fields.insert("schema".into(), json!(2));

        let path = format!("bot_settings/economy_v2_{chat_id}");
        db.set_doc(&path, Value::Object(fields.clone()), true).await?;

        let mut current = self
            .cache
            .get(&chat_id)
            .and_then(|e| e.0.as_object().cloned())
            .unwrap_or_default();
        for (k, v) in fields {
            current.insert(k, v);
        }
        self.cache
            .insert(chat_id, (Value::Object(current), Instant::now()));
        Ok(())
    }

    pub async fn set_enabled(
        &self,
        db: &Arc<dyn Database>,
        chat_id: i64,
        value: bool,
        actor: i64,
    ) -> anyhow::Result<()> {
        self.set_fields(db, chat_id, actor, json!({ "enabled": value }))
            .await
    }

    pub async fn set_announce(
        &self,
        db: &Arc<dyn Database>,
        chat_id: i64,
        value: bool,
        actor: i64,
    ) -> anyhow::Result<()> {
        self.set_fields(db, chat_id, actor, json!({ "announce": value }))
            .await
    }
}

impl Default for V2SettingsStore {
    fn default() -> Self {
        Self::new()
    }
}
