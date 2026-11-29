use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use async_trait::async_trait;
use serde_json::{json, Map, Value};
use tokio::sync::RwLock;

use crate::backend::Database;

/// Local JSON database matching Python `db.py::MockDB` exact nested structure:
/// root[collection][doc_id] = { "_data": {...}, "_subcollections": { subcol: ... } }
pub struct LocalJsonDb {
    filepath: PathBuf,
    data: RwLock<Value>,
}

impl LocalJsonDb {
    pub fn open(filepath: impl AsRef<Path>) -> Result<Self> {
        let path = filepath.as_ref().to_path_buf();
        let initial = if path.exists() {
            let content = fs::read_to_string(&path)
                .with_context(|| format!("Failed to read local DB {}", path.display()))?;
            if content.trim().is_empty() {
                json!({})
            } else {
                let parsed: Value = serde_json::from_str(&content)
                    .with_context(|| format!("Corrupt local DB JSON {}", path.display()))?;
                if !parsed.is_object() {
                    anyhow::bail!("Local database root must be an object");
                }
                parsed
            }
        } else {
            json!({})
        };

        Ok(Self {
            filepath: path,
            data: RwLock::new(initial),
        })
    }

    fn save_value(&self, value: &Value) -> Result<()> {
        if let Some(parent) = self.filepath.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let dir = self
            .filepath
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));

        let mut tmp = tempfile::Builder::new()
            .prefix("local_db.")
            .suffix(".tmp")
            .tempfile_in(dir)?;

        let serialized = serde_json::to_vec(value)?;
        tmp.write_all(&serialized)?;
        tmp.as_file().sync_all()?;

        let tmp_path = tmp.into_temp_path();
        #[cfg(windows)]
        if self.filepath.exists() {
            // tempfile::persist handles ReplaceFile / fallback safely across platforms
        }
        tmp_path
            .persist(&self.filepath)
            .map_err(|e| anyhow::anyhow!("Failed to persist local DB: {}", e.error))?;
        Ok(())
    }

    fn split_doc_path(path: &str) -> Result<Vec<&str>> {
        if path.contains(['?', '#', '\\', '\0']) {
            anyhow::bail!("Invalid characters in document path: {path}");
        }
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if segs.is_empty()
            || segs.len() % 2 != 0
            || segs.iter().any(|s| *s == "." || *s == "..")
        {
            anyhow::bail!("Invalid document path: {path}");
        }
        Ok(segs)
    }

    fn split_col_path(path: &str) -> Result<Vec<&str>> {
        if path.contains(['?', '#', '\\', '\0']) {
            anyhow::bail!("Invalid characters in collection path: {path}");
        }
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if segs.is_empty()
            || segs.len() % 2 != 1
            || segs.iter().any(|s| *s == "." || *s == "..")
        {
            anyhow::bail!("Invalid collection path: {path}");
        }
        Ok(segs)
    }

    fn navigate_doc_mut<'a>(root: &'a mut Value, segs: &[&str]) -> &'a mut Map<String, Value> {
        let mut current_col = root.as_object_mut().expect("root is object");
        let pairs = segs.len() / 2;
        for i in 0..pairs {
            let col_name = segs[i * 2];
            let doc_id = segs[i * 2 + 1];

            let col_val = current_col
                .entry(col_name.to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if !col_val.is_object() {
                *col_val = Value::Object(Map::new());
            }

            let doc_val = col_val
                .as_object_mut()
                .unwrap()
                .entry(doc_id.to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if !doc_val.is_object() {
                *doc_val = Value::Object(Map::new());
            }

            if i + 1 == pairs {
                return doc_val.as_object_mut().unwrap();
            }

            let doc_obj = doc_val.as_object_mut().unwrap();
            let subcols = doc_obj
                .entry("_subcollections".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if !subcols.is_object() {
                *subcols = Value::Object(Map::new());
            }
            current_col = subcols.as_object_mut().unwrap();
        }
        unreachable!()
    }

    fn navigate_doc_ref<'a>(root: &'a Value, segs: &[&str]) -> Option<&'a Map<String, Value>> {
        let mut current_col = root.as_object()?;
        let pairs = segs.len() / 2;
        for i in 0..pairs {
            let col_name = segs[i * 2];
            let doc_id = segs[i * 2 + 1];
            let doc_val = current_col.get(col_name)?.as_object()?.get(doc_id)?.as_object()?;
            if i + 1 == pairs {
                return Some(doc_val);
            }
            current_col = doc_val.get("_subcollections")?.as_object()?;
        }
        None
    }

    fn navigate_col_ref<'a>(root: &'a Value, segs: &[&str]) -> Option<&'a Map<String, Value>> {
        let mut current_col = root.as_object()?;
        if segs.len() == 1 {
            return current_col.get(segs[0])?.as_object();
        }
        let pairs = (segs.len() - 1) / 2;
        for i in 0..pairs {
            let col_name = segs[i * 2];
            let doc_id = segs[i * 2 + 1];
            let doc_val = current_col.get(col_name)?.as_object()?.get(doc_id)?.as_object()?;
            current_col = doc_val.get("_subcollections")?.as_object()?;
        }
        current_col.get(*segs.last().unwrap())?.as_object()
    }
}

#[async_trait]
impl Database for LocalJsonDb {
    async fn get_doc(&self, path: &str) -> Result<Option<Value>> {
        let segs = Self::split_doc_path(path)?;
        let guard = self.data.read().await;
        Ok(Self::navigate_doc_ref(&guard, &segs).and_then(|node| node.get("_data").cloned()))
    }

    async fn set_doc(&self, path: &str, data: Value, merge: bool) -> Result<()> {
        let segs = Self::split_doc_path(path)?;
        let incoming = data
            .as_object()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Document data must be a JSON object"))?;

        let mut guard = self.data.write().await;
        let doc_node = Self::navigate_doc_mut(&mut guard, &segs);
        if merge {
            if let Some(Value::Object(existing)) = doc_node.get_mut("_data") {
                for (k, v) in incoming {
                    existing.insert(k, v);
                }
            } else {
                doc_node.insert("_data".to_string(), Value::Object(incoming));
            }
        } else {
            doc_node.insert("_data".to_string(), Value::Object(incoming));
        }
        self.save_value(&guard)
    }

    async fn update_doc(&self, path: &str, fields: Map<String, Value>) -> Result<()> {
        self.set_doc(path, Value::Object(fields), true).await
    }

    async fn delete_doc(&self, path: &str) -> Result<()> {
        let segs = Self::split_doc_path(path)?;
        let mut guard = self.data.write().await;
        let mut current_col = guard.as_object_mut().expect("root is object");
        let pairs = segs.len() / 2;
        for i in 0..pairs {
            let col_name = segs[i * 2];
            let doc_id = segs[i * 2 + 1];
            let Some(col_obj) = current_col.get_mut(col_name).and_then(|v| v.as_object_mut()) else {
                return Ok(());
            };
            let Some(doc_obj) = col_obj.get_mut(doc_id).and_then(|v| v.as_object_mut()) else {
                return Ok(());
            };
            if i + 1 == pairs {
                doc_obj.remove("_data");
                break;
            }
            let Some(subcols) = doc_obj
                .get_mut("_subcollections")
                .and_then(|v| v.as_object_mut())
            else {
                return Ok(());
            };
            current_col = subcols;
        }
        self.save_value(&guard)
    }

    async fn list_collection(&self, col_path: &str) -> Result<Vec<(String, Value)>> {
        let segs = Self::split_col_path(col_path)?;
        let guard = self.data.read().await;
        let Some(col) = Self::navigate_col_ref(&guard, &segs) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for (doc_id, node) in col {
            if let Some(obj) = node.as_object() {
                if let Some(data) = obj.get("_data") {
                    out.push((doc_id.clone(), data.clone()));
                } else if obj.get("_subcollections").is_some() {
                    out.push((doc_id.clone(), json!({})));
                }
            }
        }
        Ok(out)
    }

    async fn query_gt(
        &self,
        col_path: &str,
        field: &str,
        min_val: f64,
    ) -> Result<Vec<(String, Value)>> {
        let docs = self.list_collection(col_path).await?;
        Ok(docs
            .into_iter()
            .filter(|(_, d)| {
                d.get(field)
                    .and_then(|v| v.as_f64())
                    .is_some_and(|n| n > min_val)
            })
            .collect())
    }

    async fn query_top_desc(
        &self,
        col_path: &str,
        field: &str,
        limit: usize,
    ) -> Result<Vec<(String, Value)>> {
        let mut docs = self.list_collection(col_path).await?;
        docs.sort_by(|a, b| {
            let va = a.1.get(field).and_then(|v| v.as_f64()).unwrap_or(0.0);
            let vb = b.1.get(field).and_then(|v| v.as_f64()).unwrap_or(0.0);
            vb.partial_cmp(&va).unwrap_or(std::cmp::Ordering::Equal)
        });
        docs.truncate(limit);
        Ok(docs)
    }

    fn is_local(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn round_trip_matches_python_mockdb_schema() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("local_db.json");
        let db = LocalJsonDb::open(&db_path).unwrap();

        db.set_doc(
            "chats/-100123/users/456",
            json!({"balance": 500, "full_name": "Алиса"}),
            false,
        )
        .await
        .unwrap();

        // Check raw JSON layout on disk matches MockDB
        let raw: Value = serde_json::from_str(&fs::read_to_string(&db_path).unwrap()).unwrap();
        assert_eq!(
            raw["chats"]["-100123"]["_subcollections"]["users"]["456"]["_data"]["balance"],
            500
        );

        let mut fields = Map::new();
        fields.insert("is_vip".into(), json!(true));
        db.update_doc("chats/-100123/users/456", fields)
            .await
            .unwrap();

        let doc = db.get_doc("chats/-100123/users/456").await.unwrap().unwrap();
        assert_eq!(doc["balance"], 500);
        assert_eq!(doc["is_vip"], true);

        let list = db.list_collection("chats/-100123/users").await.unwrap();
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn corrupt_json_refuses_to_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("corrupt.json");
        fs::write(&db_path, "{broken json").unwrap();
        assert!(LocalJsonDb::open(&db_path).is_err());
    }
}
