use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use lru::LruCache;
use serde_json::Value;

struct Entry {
    value: Value,
    expires_at: Instant,
}

/// Thread-safe bounded TTL/LRU cache mirroring `utils_pkg/cache_manager.py`.
pub struct GlobalCache {
    default_ttl: Duration,
    inner: Mutex<LruCache<String, Entry>>,
}

impl GlobalCache {
    pub fn new(default_ttl_secs: f64, max_size: usize) -> Self {
        let cap = NonZeroUsize::new(max_size.max(1)).unwrap();
        Self {
            default_ttl: Duration::from_secs_f64(default_ttl_secs.max(0.1)),
            inner: Mutex::new(LruCache::new(cap)),
        }
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        let mut guard = self.inner.lock().unwrap();
        let now = Instant::now();
        if let Some(entry) = guard.get(key) {
            if now < entry.expires_at {
                return Some(entry.value.clone());
            }
        }
        guard.pop(key);
        None
    }

    pub fn set(&self, key: impl Into<String>, value: Value, ttl_secs: Option<f64>) {
        let ttl = ttl_secs
            .map(Duration::from_secs_f64)
            .unwrap_or(self.default_ttl);
        let key = key.into();
        let mut guard = self.inner.lock().unwrap();
        if ttl.is_zero() {
            guard.pop(&key);
            return;
        }
        guard.put(
            key,
            Entry {
                value,
                expires_at: Instant::now() + ttl,
            },
        );
    }

    pub fn delete(&self, key: &str) {
        let mut guard = self.inner.lock().unwrap();
        guard.pop(key);
    }

    pub fn clear(&self) {
        let mut guard = self.inner.lock().unwrap();
        guard.clear();
    }
}

/// Simple generic string-keyed TTL map helper when typed caches are convenient.
pub struct TypedTtlMap<V> {
    map: Mutex<HashMap<String, (V, Instant)>>,
}

impl<V: Clone> TypedTtlMap<V> {
    pub fn new() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
        }
    }

    pub fn get(&self, key: &str) -> Option<V> {
        let mut g = self.map.lock().unwrap();
        if let Some((v, exp)) = g.get(key) {
            if Instant::now() < *exp {
                return Some(v.clone());
            }
        }
        g.remove(key);
        None
    }

    pub fn set(&self, key: impl Into<String>, val: V, ttl: Duration) {
        let mut g = self.map.lock().unwrap();
        if g.len() > 10_000 {
            g.clear();
        }
        g.insert(key.into(), (val, Instant::now() + ttl));
    }
}

impl<V: Clone> Default for TypedTtlMap<V> {
    fn default() -> Self {
        Self::new()
    }
}
