use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use async_trait::async_trait;
use serde_json::{Map, Value};
use tracing::warn;

use crate::firestore::FirestoreRestDb;
use crate::local::LocalJsonDb;

#[async_trait]
pub trait Database: Send + Sync {
    async fn get_doc(&self, path: &str) -> Result<Option<Value>>;
    async fn set_doc(&self, path: &str, data: Value, merge: bool) -> Result<()>;
    async fn update_doc(&self, path: &str, fields: Map<String, Value>) -> Result<()>;
    async fn delete_doc(&self, path: &str) -> Result<()>;
    async fn list_collection(&self, col_path: &str) -> Result<Vec<(String, Value)>>;
    async fn query_gt(
        &self,
        col_path: &str,
        field: &str,
        min_val: f64,
    ) -> Result<Vec<(String, Value)>>;
    /// Returns top N docs sorted by `field` descending.
    async fn query_top_desc(
        &self,
        col_path: &str,
        field: &str,
        limit: usize,
    ) -> Result<Vec<(String, Value)>>;
    fn is_local(&self) -> bool;
}

pub fn init_db(
    db_backend: &str,
    local_db_path: &str,
    firebase_key_path: &str,
    firebase_json_env: Option<&str>,
) -> Result<Arc<dyn Database>> {
    let backend = db_backend.trim().to_lowercase();
    if !matches!(backend.as_str(), "auto" | "firestore" | "local") {
        anyhow::bail!("DB_BACKEND must be auto, firestore or local");
    }

    let has_fb_json = firebase_json_env.is_some_and(|s| !s.trim().is_empty());
    let has_key_file = !firebase_key_path.trim().is_empty() && Path::new(firebase_key_path).exists();
    let has_credentials = has_fb_json || has_key_file;

    if backend == "local" || (backend == "auto" && !has_credentials) {
        warn!("Local development database selected ({local_db_path}); use Firestore for production transactions");
        let db = LocalJsonDb::open(local_db_path)?;
        return Ok(Arc::new(db));
    }

    if !has_credentials {
        anyhow::bail!("Firestore credentials are required for DB_BACKEND=firestore");
    }

    // Fail closed: never silently fall back to local JSON on Firebase errors.
    let db = if let Some(raw_json) = firebase_json_env.filter(|s| !s.trim().is_empty()) {
        FirestoreRestDb::from_json_str(raw_json)?
    } else {
        FirestoreRestDb::from_key_file(firebase_key_path)?
    };
    Ok(Arc::new(db))
}
