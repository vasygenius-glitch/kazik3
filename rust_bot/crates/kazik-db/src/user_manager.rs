use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use dashmap::{DashMap, DashSet};
use lru::LruCache;
use serde_json::{json, Map, Value};
use tokio::sync::Mutex;
use tracing::{debug, error, warn};

use crate::backend::Database;

pub const CACHE_TTL: f64 = 3600.0;
pub const MAX_CACHE_SIZE: usize = 3000;
pub const FLUSH_BATCH_SIZE: usize = 100;
pub const FLUSH_INTERVAL: f64 = 20.0;
pub const LOCK_CLEANUP_THRESHOLD: usize = 4000;

pub const LARGE_TX_THRESHOLD: i64 = 500_000;
pub const DEFAULT_START_BALANCE: i64 = 500;
pub const BASE_BONUS: i64 = 150;

pub const BONUS_COOLDOWN: f64 = 14_400.0;
pub const DAILY_COOLDOWN: f64 = 79_200.0;

pub const BIZ_COUNT_CAP: i64 = 10;
pub const BIZ_LEVEL_BONUS: f64 = 0.5;

pub type UserKey = (i64, i64); // (chat_id, user_id)

#[derive(Clone)]
struct CacheEntry {
    data: Value,
    timestamp: f64,
    rev: u64,
}

pub fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub fn default_ai_memory() -> Value {
    json!({ "v": 3, "g": {} })
}

pub fn default_user_data(full_name: &str) -> Value {
    json!({
        "balance": DEFAULT_START_BALANCE,
        "bank_deposit": 0,
        "bank_name": null,
        "last_bonus_time": 0,
        "last_daily_time": 0,
        "last_work_time": 0,
        "last_crime_time": 0,
        "inventory": {},
        "biz_levels": {},
        "warns": [],
        "is_banned": false,
        "hide_in_top": false,
        "full_name": full_name,
        "is_vip": false,
        "is_banker": false,
        "debts": {},
        "escort_count": 0,
        "meme_cards": {},
        "opened_cases_count": 0,
        "ai_memory": default_ai_memory(),
        "prestige_level": 0,
        "last_prestige_time": 0.0,
        "unsettled_transfers": []
    })
}

pub struct UserManager {
    db: Arc<dyn Database>,
    cache: Mutex<LruCache<UserKey, CacheEntry>>,
    dirty_overflow: DashMap<UserKey, CacheEntry>,
    rev_counter: AtomicU64,
    username_index: DashMap<(i64, String), i64>,
    username_miss_cache: DashMap<(i64, String), f64>,
    dirty: DashSet<UserKey>,
    locks: DashMap<UserKey, Arc<Mutex<()>>>,
    flush_lock: Mutex<()>,
    primary_chat_cache: DashMap<i64, i64>,
    known_chats_cache: DashMap<i64, Map<String, Value>>,
    mapping_synced_at: DashMap<(i64, i64), (f64, String)>,
}

impl UserManager {
    pub fn new(db: Arc<dyn Database>) -> Self {
        let cap = NonZeroUsize::new(MAX_CACHE_SIZE * 2).unwrap();
        Self {
            db,
            cache: Mutex::new(LruCache::new(cap)),
            dirty_overflow: DashMap::new(),
            rev_counter: AtomicU64::new(1),
            username_index: DashMap::new(),
            username_miss_cache: DashMap::new(),
            dirty: DashSet::new(),
            locks: DashMap::new(),
            flush_lock: Mutex::new(()),
            primary_chat_cache: DashMap::new(),
            known_chats_cache: DashMap::new(),
            mapping_synced_at: DashMap::new(),
        }
    }

    pub fn db(&self) -> &Arc<dyn Database> {
        &self.db
    }

    pub fn get_user_primary_chat(&self, user_id: i64) -> Option<i64> {
        self.primary_chat_cache.get(&user_id).map(|v| *v)
    }

    pub fn set_user_primary_chat_cached(&self, user_id: i64, chat_id: i64) {
        self.primary_chat_cache.insert(user_id, chat_id);
    }

    pub fn get_known_chats_cached(&self, user_id: i64) -> Option<Map<String, Value>> {
        self.known_chats_cache.get(&user_id).map(|v| v.clone())
    }

    pub fn set_known_chats_cached(&self, user_id: i64, known: Map<String, Value>) {
        self.known_chats_cache.insert(user_id, known);
    }

    pub async fn load_user_primary_chat(&self, user_id: i64) -> Option<i64> {
        if let Some(cid) = self.primary_chat_cache.get(&user_id) {
            return Some(*cid);
        }
        let path = format!("user_mappings/{user_id}");
        match self.db.get_doc(&path).await {
            Ok(Some(data)) => {
                if let Some(primary_id) = data.get("primary_chat_id").and_then(|v| v.as_i64()) {
                    self.primary_chat_cache.insert(user_id, primary_id);
                    if let Some(known) = data.get("known_chats").and_then(|v| v.as_object()) {
                        self.known_chats_cache.insert(user_id, known.clone());
                    }
                    return Some(primary_id);
                }
            }
            Ok(None) => {}
            Err(e) => {
                debug!("Failed to load user mapping for {}: {}", user_id, e);
            }
        }
        None
    }

    pub fn record_user_chat_activity(
        self: &Arc<Self>,
        user_id: i64,
        chat_id: i64,
        chat_title: Option<&str>,
    ) {
        if chat_id > 0 {
            return;
        }
        let now = now_secs();
        let title = chat_title.unwrap_or("Группа").to_string();
        let known_snapshot = {
            let mut entry = self.known_chats_cache.entry(user_id).or_default();
            entry.insert(
                chat_id.to_string(),
                json!({ "title": title, "last_seen": now }),
            );
            entry.clone()
        };

        self.primary_chat_cache.entry(user_id).or_insert(chat_id);

        // Throttle Firestore user_mappings sync to once per 30 minutes per (user, chat)
        // unless chat title changed, preventing massive Firestore read/write quota burn.
        if let Some(prev) = self.mapping_synced_at.get(&(user_id, chat_id)) {
            if now - prev.0 < 1800.0 && prev.1 == title {
                return;
            }
        }
        self.mapping_synced_at
            .insert((user_id, chat_id), (now, title.clone()));

        let mgr = Arc::clone(self);
        tokio::spawn(async move {
            let path = format!("user_mappings/{user_id}");
            let (is_pinned, existing_known) = match mgr.db.get_doc(&path).await {
                Ok(Some(doc)) => (
                    doc.get("is_pinned")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    doc.get("known_chats")
                        .and_then(|v| v.as_object())
                        .cloned(),
                ),
                Ok(None) => (false, None),
                Err(e) => {
                    debug!("Failed to read user mapping for {}: {}", user_id, e);
                    return;
                }
            };
            let mut merged_known = existing_known.unwrap_or_default();
            for (k, v) in known_snapshot {
                merged_known.insert(k, v);
            }
            let mut update_data = Map::new();
            update_data.insert("known_chats".into(), Value::Object(merged_known));
            update_data.insert("last_updated".into(), json!(now_secs()));
            if !is_pinned {
                update_data.insert("primary_chat_id".into(), json!(chat_id));
                update_data.insert("primary_chat_title".into(), json!(title));
                mgr.primary_chat_cache.insert(user_id, chat_id);
            }
            if let Err(e) = mgr
                .db
                .set_doc(&path, Value::Object(update_data), true)
                .await
            {
                debug!("Error saving user mapping for {}: {}", user_id, e);
            }
        });
    }

    /// Returns `(chat_id, user_id)` pairs currently in memory cache that have `scabies`
    /// in their `diseases` map and `balance >= 50`. Zero Firestore reads.
    pub async fn cached_scabies_candidates(&self) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        {
            let guard = self.cache.lock().await;
            for (&(cid, uid), entry) in guard.iter() {
                let has_scabies = entry
                    .data
                    .get("diseases")
                    .and_then(|v| v.as_object())
                    .is_some_and(|m| m.contains_key("scabies"));
                let bal = entry
                    .data
                    .get("balance")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                if has_scabies && bal >= 50 {
                    out.push((cid, uid));
                }
            }
        }
        for item in self.dirty_overflow.iter() {
            let &(cid, uid) = item.key();
            if out.contains(&(cid, uid)) {
                continue;
            }
            let entry = item.value();
            let has_scabies = entry
                .data
                .get("diseases")
                .and_then(|v| v.as_object())
                .is_some_and(|m| m.contains_key("scabies"));
            let bal = entry
                .data
                .get("balance")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if has_scabies && bal >= 50 {
                out.push((cid, uid));
            }
        }
        out
    }

    pub fn resolve_chat_id(&self, chat_id: i64, user_id: i64) -> i64 {
        if chat_id > 0 || chat_id == user_id {
            if let Some(primary) = self.get_user_primary_chat(user_id) {
                return primary;
            }
        }
        chat_id
    }

    pub fn normalize_ids(&self, chat_id: i64, user_id: i64) -> UserKey {
        (self.resolve_chat_id(chat_id, user_id), user_id)
    }

    pub fn user_doc_path(&self, chat_id: i64, user_id: i64) -> String {
        let (cid, uid) = self.normalize_ids(chat_id, user_id);
        format!("chats/{cid}/users/{uid}")
    }

    pub fn get_user_lock(&self, chat_id: i64, user_id: i64) -> Arc<Mutex<()>> {
        let key = self.normalize_ids(chat_id, user_id);
        self.locks
            .entry(key)
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    /// Acquires locks for two distinct users in deterministic ascending order to prevent deadlocks.
    pub fn ordered_user_pair(&self, _chat_id: i64, uid_a: i64, uid_b: i64) -> (i64, i64) {
        if uid_a <= uid_b {
            (uid_a, uid_b)
        } else {
            (uid_b, uid_a)
        }
    }

    fn remove_username_from_index(&self, chat_id: i64, data: &Value) {
        if let Some(uname) = data.get("username").and_then(|v| v.as_str()) {
            self.username_index.remove(&(chat_id, uname.to_lowercase()));
        }
    }

    pub async fn get_from_cache(&self, chat_id: i64, user_id: i64) -> Option<Value> {
        let key = self.normalize_ids(chat_id, user_id);
        {
            let mut cache = self.cache.lock().await;
            if let Some(entry) = cache.get(&key).cloned() {
                if now_secs() - entry.timestamp >= CACHE_TTL {
                    if self.dirty.contains(&key) {
                        return Some(entry.data);
                    }
                    if let Some(popped) = cache.pop(&key) {
                        self.remove_username_from_index(key.0, &popped.data);
                    }
                    self.dirty.remove(&key);
                    return None;
                }
                return Some(entry.data);
            }
        }
        self.dirty_overflow.get(&key).map(|e| e.data.clone())
    }

    pub async fn set_in_cache(&self, chat_id: i64, user_id: i64, data: Value) {
        let key = self.normalize_ids(chat_id, user_id);
        let mut cache = self.cache.lock().await;
        if let Some(old) = cache.peek(&key) {
            self.remove_username_from_index(key.0, &old.data);
        }

        if !cache.contains(&key) && cache.len() >= MAX_CACHE_SIZE {
            // Evict least-recently-used non-dirty entry if any.
            let candidate = cache
                .iter()
                .rev()
                .find(|(k, _)| !self.dirty.contains(*k))
                .map(|(k, _)| *k);
            if let Some(evict_key) = candidate {
                if let Some(old) = cache.pop(&evict_key) {
                    self.remove_username_from_index(evict_key.0, &old.data);
                }
            }
        }

        if let Some(uname) = data.get("username").and_then(|v| v.as_str()) {
            let lower = uname.trim_start_matches('@').to_lowercase();
            if !lower.is_empty() {
                self.username_index.insert((key.0, lower.clone()), key.1);
                self.username_miss_cache.remove(&(key.0, lower));
            }
        }

        let rev = self.rev_counter.fetch_add(1, Ordering::Relaxed);
        let entry = CacheEntry {
            data,
            timestamp: now_secs(),
            rev,
        };
        if let Some((ev_k, ev_v)) = cache.push(key, entry) {
            if ev_k != key {
                self.remove_username_from_index(ev_k.0, &ev_v.data);
                if self.dirty.contains(&ev_k) {
                    self.dirty_overflow.insert(ev_k, ev_v);
                }
            }
        }
        self.dirty_overflow.remove(&key);
    }

    pub fn mark_dirty(&self, chat_id: i64, user_id: i64) {
        let key = self.normalize_ids(chat_id, user_id);
        self.dirty.insert(key);
    }

    pub fn dirty_len(&self) -> usize {
        self.dirty.len()
    }

    pub async fn invalidate_user_cache(&self, chat_id: i64, user_id: i64) {
        let key = self.normalize_ids(chat_id, user_id);
        let mut cache = self.cache.lock().await;
        if let Some(old) = cache.pop(&key) {
            self.remove_username_from_index(key.0, &old.data);
        }
        if let Some((_, old)) = self.dirty_overflow.remove(&key) {
            self.remove_username_from_index(key.0, &old.data);
        }
        self.dirty.remove(&key);
    }

    pub async fn discard_user_cache(&self) {
        let _flush_guard = self.flush_lock.lock().await;
        let mut cache = self.cache.lock().await;
        cache.clear();
        self.dirty_overflow.clear();
        self.username_index.clear();
        self.username_miss_cache.clear();
        self.dirty.clear();
    }

    pub async fn clear_user_cache_safely(&self) {
        let _ = self.flush_user_data_blocking().await;
        let mut cache = self.cache.lock().await;
        let non_dirty: Vec<UserKey> = cache
            .iter()
            .filter(|(k, _)| !self.dirty.contains(*k))
            .map(|(k, _)| *k)
            .collect();
        for k in non_dirty {
            if let Some(old) = cache.pop(&k) {
                self.remove_username_from_index(k.0, &old.data);
            }
        }
        if self.dirty.is_empty() {
            cache.clear();
            self.dirty_overflow.clear();
            self.username_index.clear();
        }
    }

    pub async fn flush_user_cache_immediately(&self, chat_id: i64, user_id: i64) -> Result<()> {
        let key = self.normalize_ids(chat_id, user_id);
        if !self.dirty.contains(&key) {
            return Ok(());
        }
        let lock = self.get_user_lock(key.0, key.1);
        let _guard = lock.lock().await;
        self.flush_single_user_locked(key).await
    }

    async fn flush_single_user_locked(&self, key: UserKey) -> Result<()> {
        let entry = {
            let cache = self.cache.lock().await;
            cache.peek(&key).cloned()
        }
        .or_else(|| self.dirty_overflow.get(&key).map(|e| e.value().clone()));
        let Some(entry) = entry else {
            self.dirty.remove(&key);
            return Ok(());
        };
        let path = format!("chats/{}/users/{}", key.0, key.1);
        self.db.set_doc(&path, entry.data.clone(), true).await?;

        let cache = self.cache.lock().await;
        let curr_rev = cache
            .peek(&key)
            .map(|e| e.rev)
            .or_else(|| self.dirty_overflow.get(&key).map(|e| e.rev));
        if curr_rev == Some(entry.rev) {
            self.dirty.remove(&key);
            self.dirty_overflow.remove(&key);
        }
        Ok(())
    }

    pub async fn flush_user_data(&self) -> bool {
        if self.dirty.is_empty() {
            return false;
        }
        let Ok(_flush_guard) = self.flush_lock.try_lock() else {
            return false;
        };
        self.flush_user_data_inner().await
    }

    pub async fn flush_user_data_blocking(&self) -> bool {
        if self.dirty.is_empty() {
            return false;
        }
        let _flush_guard = self.flush_lock.lock().await;
        self.flush_user_data_inner().await
    }

    async fn flush_user_data_inner(&self) -> bool {
        let keys: Vec<UserKey> = self.dirty.iter().map(|r| *r).collect();
        let mut quota_hit = false;

        'flush_outer: for chunk in keys.chunks(FLUSH_BATCH_SIZE) {
            for &key in chunk {
                let lock = self.get_user_lock(key.0, key.1);
                let _guard = lock.lock().await;
                if let Err(e) = self.flush_single_user_locked(key).await {
                    let msg = e.to_string();
                    self.dirty.insert(key);
                    if msg.contains("429")
                        || msg.contains("Quota exceeded")
                        || msg.contains("RESOURCE_EXHAUSTED")
                    {
                        quota_hit = true;
                        warn!(
                            "Firestore quota (429) exceeded for {:?}; keeping in RAM and pausing flush",
                            key
                        );
                        break 'flush_outer;
                    } else {
                        error!("Failed flushing user {:?}: {}", key, msg);
                    }
                }
            }
        }

        quota_hit
    }

    async fn cleanup_unused_locks(&self) {
        if self.locks.len() < LOCK_CLEANUP_THRESHOLD {
            return;
        }
        let cached_keys: HashSet<UserKey> = {
            let cache = self.cache.lock().await;
            cache.iter().map(|(k, _)| *k).collect()
        };
        let candidates: Vec<UserKey> = self
            .locks
            .iter()
            .filter(|entry| !cached_keys.contains(entry.key()))
            .map(|entry| *entry.key())
            .collect();
        for key in candidates {
            self.locks
                .remove_if(&key, |_, v| Arc::strong_count(v) == 1 && v.try_lock().is_ok());
        }
    }

    pub async fn flush_user_data_task(self: Arc<Self>) {
        let mut backoff = FLUSH_INTERVAL;
        loop {
            tokio::time::sleep(Duration::from_secs_f64(backoff)).await;
            let quota_hit = self.flush_user_data().await;
            if quota_hit {
                backoff = (backoff * 2.0).min(600.0);
                warn!(
                    "Quota hit; increasing flush interval to {:.0}s",
                    backoff
                );
            } else {
                backoff = FLUSH_INTERVAL;
            }
            self.cleanup_unused_locks().await;
        }
    }

    pub async fn get_user_data(
        &self,
        chat_id: i64,
        user_id: i64,
        full_name: Option<&str>,
        username: Option<&str>,
    ) -> Result<Value> {
        let (cid, uid) = self.normalize_ids(chat_id, user_id);
        if let Some(cached) = self.get_from_cache(cid, uid).await {
            let needs_update = full_name
                .filter(|s| !s.is_empty())
                .is_some_and(|n| cached.get("full_name").and_then(|v| v.as_str()) != Some(n))
                || username.is_some_and(|u| {
                    cached.get("username").and_then(|v| v.as_str()) != Some(u)
                });
            if !needs_update {
                return Ok(cached);
            }
        }

        let lock = self.get_user_lock(cid, uid);
        let _guard = lock.lock().await;
        self.get_user_data_locked(cid, uid, full_name, username)
            .await
    }

    /// Reads/initializes user data when the caller ALREADY holds `get_user_lock(chat_id, user_id)`.
    pub async fn get_user_data_locked(
        &self,
        chat_id: i64,
        user_id: i64,
        full_name: Option<&str>,
        username: Option<&str>,
    ) -> Result<Value> {
        let (cid, uid) = self.normalize_ids(chat_id, user_id);
        if let Some(mut cached) = self.get_from_cache(cid, uid).await {
            let mut updated = false;
            if let Some(name) = full_name.filter(|s| !s.is_empty()) {
                if cached.get("full_name").and_then(|v| v.as_str()) != Some(name) {
                    cached["full_name"] = json!(name);
                    updated = true;
                }
            }
            if let Some(uname) = username {
                if cached.get("username").and_then(|v| v.as_str()) != Some(uname) {
                    cached["username"] = json!(uname);
                    updated = true;
                }
            }
            if updated {
                self.set_in_cache(cid, uid, cached.clone()).await;
                self.mark_dirty(cid, uid);
            }
            return Ok(cached);
        }

        let path = format!("chats/{cid}/users/{uid}");
        let loaded = match self.db.get_doc(&path).await {
            Ok(doc) => doc,
            Err(e) => {
                warn!("get_user_data({cid}, {uid}) failed: {e}");
                return Err(e);
            }
        };
        if let Some(mut data) = loaded {
            let mut updated = false;
            if let Some(name) = full_name.filter(|s| !s.is_empty()) {
                if data.get("full_name").and_then(|v| v.as_str()) != Some(name) {
                    data["full_name"] = json!(name);
                    updated = true;
                }
            }
            if let Some(uname) = username {
                if data.get("username").and_then(|v| v.as_str()) != Some(uname) {
                    data["username"] = json!(uname);
                    updated = true;
                }
            }
            self.set_in_cache(cid, uid, data.clone()).await;
            if updated {
                self.mark_dirty(cid, uid);
            }
            return Ok(data);
        }

        let mut def = default_user_data(full_name.filter(|s| !s.is_empty()).unwrap_or("Игрок"));
        if let Some(uname) = username {
            def["username"] = json!(uname);
        }
        self.set_in_cache(cid, uid, def.clone()).await;
        self.mark_dirty(cid, uid);
        Ok(def)
    }

    pub async fn update_user_balance(
        &self,
        chat_id: i64,
        user_id: i64,
        amount: i64,
        min_balance: Option<i64>,
    ) -> Result<Option<i64>> {
        let (cid, uid) = self.normalize_ids(chat_id, user_id);
        let lock = self.get_user_lock(cid, uid);
        let _guard = lock.lock().await;

        let mut data = self.get_user_data_locked(cid, uid, None, None).await?;
        let current = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        let Some(new_balance) = current.checked_add(amount) else {
            return Ok(None);
        };
        if let Some(min_b) = min_balance {
            if new_balance < min_b {
                return Ok(None);
            }
        }
        data["balance"] = json!(new_balance);
        self.set_in_cache(cid, uid, data).await;
        self.mark_dirty(cid, uid);
        Ok(Some(new_balance))
    }

    pub async fn update_user_field(
        &self,
        chat_id: i64,
        user_id: i64,
        field: &str,
        value: Value,
    ) -> Result<()> {
        let (cid, uid) = self.normalize_ids(chat_id, user_id);
        let lock = self.get_user_lock(cid, uid);
        let _guard = lock.lock().await;

        let mut data = self.get_user_data_locked(cid, uid, None, None).await?;
        data[field] = value;
        self.set_in_cache(cid, uid, data).await;
        self.mark_dirty(cid, uid);
        self.flush_single_user_locked((cid, uid)).await?;
        Ok(())
    }

    pub async fn add_item_to_inventory(
        &self,
        chat_id: i64,
        user_id: i64,
        item_name: &str,
        count: i64,
        is_business: bool,
    ) -> Result<bool> {
        if count <= 0 {
            return Ok(false);
        }
        let (cid, uid) = self.normalize_ids(chat_id, user_id);
        let lock = self.get_user_lock(cid, uid);
        let _guard = lock.lock().await;

        let mut data = self.get_user_data_locked(cid, uid, None, None).await?;
        let mut inv = data
            .get("inventory")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let prev = inv.get(item_name).and_then(|v| v.as_i64()).unwrap_or(0);
        inv.insert(item_name.to_string(), json!(prev.saturating_add(count)));
        data["inventory"] = Value::Object(inv);

        if is_business {
            let mut biz_levels = data
                .get("biz_levels")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            if !biz_levels.contains_key(item_name) {
                biz_levels.insert(item_name.to_string(), json!(1));
                data["biz_levels"] = Value::Object(biz_levels);
            }
        }

        self.set_in_cache(cid, uid, data).await;
        self.mark_dirty(cid, uid);
        self.flush_single_user_locked((cid, uid)).await?;
        Ok(true)
    }

    pub async fn remove_item_from_inventory(
        &self,
        chat_id: i64,
        user_id: i64,
        item_name: &str,
        count: i64,
    ) -> Result<bool> {
        if count <= 0 {
            return Ok(false);
        }
        let (cid, uid) = self.normalize_ids(chat_id, user_id);
        let lock = self.get_user_lock(cid, uid);
        let _guard = lock.lock().await;

        let mut data = self.get_user_data_locked(cid, uid, None, None).await?;
        let mut inv = data
            .get("inventory")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let prev = inv.get(item_name).and_then(|v| v.as_i64()).unwrap_or(0);
        if prev < count {
            return Ok(false);
        }
        let mut biz_levels = data
            .get("biz_levels")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let next = prev - count;
        if next <= 0 {
            inv.remove(item_name);
            biz_levels.remove(item_name);
        } else {
            inv.insert(item_name.to_string(), json!(next));
        }

        data["inventory"] = Value::Object(inv);
        data["biz_levels"] = Value::Object(biz_levels);
        self.set_in_cache(cid, uid, data).await;
        self.mark_dirty(cid, uid);
        self.flush_single_user_locked((cid, uid)).await?;
        Ok(true)
    }

    pub async fn find_user_by_username(&self, chat_id: i64, username: &str) -> Option<i64> {
        let clean = username.trim().trim_start_matches('@').to_lowercase();
        if clean.is_empty() {
            return None;
        }
        let cid = self.resolve_chat_id(chat_id, 0);
        if let Some(entry) = self.username_index.get(&(cid, clean.clone())) {
            return Some(*entry);
        }
        if cid != chat_id {
            if let Some(entry) = self.username_index.get(&(chat_id, clean.clone())) {
                return Some(*entry);
            }
        }
        let now = now_secs();
        if let Some(ts) = self.username_miss_cache.get(&(chat_id, clean.clone())) {
            if now - *ts < 120.0 {
                return None;
            }
        }
        let col = format!("chats/{chat_id}/users");
        if let Ok(docs) = self.db.list_collection(&col).await {
            let mut matched = None;
            for (doc_id, data) in docs {
                if let Some(uname) = data.get("username").and_then(|v| v.as_str()) {
                    let u_clean = uname.trim().trim_start_matches('@').to_lowercase();
                    if !u_clean.is_empty() {
                        if let Ok(uid) = doc_id.parse::<i64>() {
                            self.username_index.insert((chat_id, u_clean.clone()), uid);
                            if u_clean == clean {
                                matched = Some(uid);
                            }
                        }
                    }
                }
            }
            if matched.is_some() {
                self.username_miss_cache.remove(&(chat_id, clean));
                return matched;
            }
            if self.username_miss_cache.len() > 2000 {
                self.username_miss_cache.clear();
            }
            self.username_miss_cache.insert((chat_id, clean), now);
        } else {
            self.username_miss_cache.insert((chat_id, clean), now);
        }
        None
    }

    pub async fn get_user_by_username_or_id(
        &self,
        chat_id: i64,
        identifier: &str,
    ) -> Option<(i64, Value)> {
        let trimmed = identifier.trim();
        if trimmed.is_empty() {
            return None;
        }
        let raw = trimmed.trim_start_matches('@');
        if let Ok(uid) = raw.parse::<i64>() {
            let (eff_cid, eff_uid) = self.normalize_ids(chat_id, uid);
            if let Some(cached) = self.get_from_cache(eff_cid, eff_uid).await {
                return Some((uid, cached));
            }
            let path = format!("chats/{eff_cid}/users/{eff_uid}");
            if let Ok(Some(data)) = self.db.get_doc(&path).await {
                self.set_in_cache(eff_cid, eff_uid, data.clone()).await;
                return Some((uid, data));
            }
        }
        if let Some(uid) = self.find_user_by_username(chat_id, trimmed).await {
            if let Ok(data) = self.get_user_data(chat_id, uid, None, None).await {
                return Some((uid, data));
            }
        }
        None
    }

    pub async fn wipe_user_data(
        &self,
        chat_id: i64,
        user_id: i64,
        preserve_dictors_inv: Option<Value>,
    ) -> Result<bool> {
        let key = self.normalize_ids(chat_id, user_id);
        let lock = self.get_user_lock(key.0, key.1);
        let _guard = lock.lock().await;

        let cur = self.get_user_data_locked(key.0, key.1, None, None).await?;
        let full_name = cur
            .get("full_name")
            .and_then(|v| v.as_str())
            .unwrap_or("Player")
            .to_string();
        let was_banned = cur
            .get("is_banned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let mut next = default_user_data(&full_name);
        if let Some(inv) = preserve_dictors_inv {
            next["inventory"] = inv;
        }
        next["crypto_portfolio"] = json!({});
        next["stocks_portfolio"] = json!({});
        next["pet"] = json!({});
        next["skills"] = json!({});
        next["diseases"] = json!({});
        next["crypto_banned"] = json!(false);
        next["is_banned"] = json!(was_banned);

        let path = format!("chats/{}/users/{}", key.0, key.1);
        self.db.set_doc(&path, next, false).await?;
        self.invalidate_user_cache(key.0, key.1).await;
        Ok(true)
    }
}

pub fn record_unsettled_transfer(user_data: &mut Value, amount: i64) {
    if amount <= 0 {
        return;
    }
    let now = now_secs();
    let history = user_data
        .get("unsettled_transfers")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut clean: Vec<Value> = history
        .into_iter()
        .filter(|e| {
            e.get("ts")
                .and_then(|v| v.as_f64())
                .is_some_and(|ts| now - ts < 86_400.0)
        })
        .collect();
    clean.push(json!({ "amount": amount, "ts": now }));
    if clean.len() > 50 {
        let drop_n = clean.len() - 50;
        clean.drain(0..drop_n);
    }
    user_data["unsettled_transfers"] = Value::Array(clean);
}

pub fn get_unsettled_transfers_24h(user_data: &Value) -> i64 {
    let Some(history) = user_data
        .get("unsettled_transfers")
        .and_then(|v| v.as_array())
    else {
        return 0;
    };
    let now = now_secs();
    history
        .iter()
        .filter_map(|e| {
            let ts = e.get("ts").and_then(|v| v.as_f64())?;
            let amt = e.get("amount").and_then(|v| v.as_i64())?;
            if now - ts < 86_400.0 && amt > 0 {
                Some(amt)
            } else {
                None
            }
        })
        .sum()
}
