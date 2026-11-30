use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chrono::{TimeZone, Utc};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use kazik_db::user_manager::now_secs;
use serde_json::{json, Map, Value};
use tracing::{error, info};

use crate::state::AppState;
use crate::utils::check_maintenance;

const BACKUP_COLLECTION: &str = "backups";
const BACKUP_INTERVAL_LOCAL_SECS: f64 = 86_400.0;
const BACKUP_INTERVAL_REMOTE_SECS: f64 = 259_200.0; // Every 3 days on Firestore to preserve Spark quota
const BACKUP_FAILURE_COOLDOWN_SECS: f64 = 86_400.0;
const RETENTION_DAYS: i64 = 7;
const MAX_PAYLOAD_LEN: usize = 950_000;
const MAX_DECODED_BYTES: usize = 50 * 1024 * 1024;
const ALLOWED_TOP_SECTIONS: &[&str] = &["users", "banks", "clans"];

pub fn encode_backup(data: &Value) -> anyhow::Result<String> {
    let raw = serde_json::to_vec(data)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw)?;
    let compressed = encoder.finish()?;
    Ok(B64.encode(compressed))
}

pub fn decode_backup(payload_b64: &str) -> anyhow::Result<Value> {
    let compressed = B64.decode(payload_b64.as_bytes())?;
    let decoder = GzDecoder::new(&compressed[..]);
    let mut limited = decoder.take((MAX_DECODED_BYTES + 1) as u64);
    let mut raw = Vec::new();
    limited.read_to_end(&mut raw)?;
    if raw.len() > MAX_DECODED_BYTES {
        anyhow::bail!("Backup exceeds decoded size limit");
    }
    let val: Value = serde_json::from_slice(&raw)?;
    Ok(val)
}

pub fn validate_backup(data: &Value) -> Result<(), String> {
    let Some(obj) = data.as_object() else {
        return Err("Backup root must be a dict".to_string());
    };
    if let Some(ver_val) = obj.get("version") {
        let ver = ver_val.as_i64().unwrap_or(0);
        if ver < 2 {
            return Err(format!("Unsupported backup version: {ver_val:?}"));
        }
    }
    if let Some(ts) = obj.get("timestamp") {
        if !ts.is_number() {
            return Err("Invalid backup timestamp".to_string());
        }
    }
    let Some(chats) = obj.get("chats").and_then(|v| v.as_object()) else {
        return Err("Backup chats must be a dict".to_string());
    };
    for (cid, sections) in chats {
        let Some(sec_obj) = sections.as_object() else {
            return Err(format!("Chat {cid} sections must be a dict"));
        };
        for (sec_name, docs) in sec_obj {
            if !ALLOWED_TOP_SECTIONS.contains(&sec_name.as_str()) {
                return Err(format!("Unexpected backup section: {sec_name}"));
            }
            let Some(docs_obj) = docs.as_object() else {
                return Err(format!("Backup section {sec_name} in {cid} must be a dict"));
            };
            for (doc_id, fields) in docs_obj {
                let Some(fobj) = fields.as_object() else {
                    return Err(format!("Backup doc {cid}/{sec_name}/{doc_id} must be a dict"));
                };
                if sec_name == "users" {
                    if let Some(dep) = fobj.get("bank_deposit") {
                        let ok = dep.as_f64().is_some_and(|n| n.is_finite() && n >= 0.0);
                        if !ok {
                            return Err(format!("Invalid bank_deposit for {cid}/{doc_id}"));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

pub async fn backup_database(state: &AppState) -> Result<String, String> {
    backup_database_with_prefix(state, "backup").await
}

async fn backup_database_with_prefix(state: &AppState, prefix: &str) -> Result<String, String> {
    let _ = state.user_mgr.flush_user_data_blocking().await;
    let now_ts = now_secs() as i64;
    let dt_str = Utc
        .timestamp_opt(now_ts, 0)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| now_ts.to_string());

    let mut chat_ids: BTreeSet<String> = BTreeSet::new();
    match state.db.list_collection("chats").await {
        Ok(chats_docs) => {
            for (cid, _) in chats_docs {
                chat_ids.insert(cid);
            }
        }
        Err(e) => {
            let msg = e.to_string();
            if msg.contains("429") || msg.contains("Quota exceeded") || msg.contains("RESOURCE_EXHAUSTED") {
                return Err(format!("Firestore quota exceeded while listing chats: {msg}"));
            }
        }
    }
    let wl = state.get_whitelist(false).await;
    for cid in wl.keys() {
        chat_ids.insert(cid.to_string());
    }

    let mut chats_map = Map::new();
    for cid in chat_ids {
        let mut sec_map = Map::new();
        for sec in ALLOWED_TOP_SECTIONS {
            let mut docs_map = Map::new();
            match state.db.list_collection(&format!("chats/{cid}/{sec}")).await {
                Ok(docs) => {
                    for (doc_id, val) in docs {
                        docs_map.insert(doc_id, val);
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    if msg.contains("429") || msg.contains("Quota exceeded") || msg.contains("RESOURCE_EXHAUSTED") {
                        return Err(format!("Firestore quota exceeded at chats/{cid}/{sec}: {msg}"));
                    }
                }
            }
            sec_map.insert((*sec).to_string(), Value::Object(docs_map));
        }
        chats_map.insert(cid, Value::Object(sec_map));
    }

    let backup_data = json!({
        "timestamp": now_ts,
        "datetime": dt_str,
        "version": 2,
        "chats": chats_map,
    });

    let payload = encode_backup(&backup_data).map_err(|e| format!("Encode error: {e}"))?;
    if payload.len() > MAX_PAYLOAD_LEN {
        return Err(format!("Backup too large ({} bytes)", payload.len()));
    }

    let doc_id = format!("{prefix}_{now_ts}");
    state
        .db
        .set_doc(
            &format!("{BACKUP_COLLECTION}/{doc_id}"),
            json!({
                "timestamp": now_ts,
                "datetime": dt_str,
                "version": 2,
                "payload": payload,
            }),
            false,
        )
        .await
        .map_err(|e| format!("DB save error: {e}"))?;

    // Retention cleanup (> 7 days)
    let cutoff = now_ts - RETENTION_DAYS * 86_400;
    if let Ok(all_backups) = state.db.list_collection(BACKUP_COLLECTION).await {
        for (bid, bdata) in all_backups {
            let ts = bdata.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(now_ts);
            if ts < cutoff {
                let _ = state.db.delete_doc(&format!("{BACKUP_COLLECTION}/{bid}")).await;
            }
        }
    }

    info!("Database backup created: {doc_id}");
    Ok(doc_id)
}

pub async fn restore_database(state: &AppState, backup_id: &str) -> Result<(), String> {
    if !check_maintenance(&state.db, &state.cache).await {
        return Err("Включите режим тех. работ перед восстановлением базы.".to_string());
    }
    let Some(bdoc) = state
        .db
        .get_doc(&format!("{BACKUP_COLLECTION}/{backup_id}"))
        .await
        .map_err(|e| format!("DB error: {e}"))?
    else {
        return Err("Backup not found".to_string());
    };
    let Some(payload) = bdoc.get("payload").and_then(|v| v.as_str()) else {
        return Err("Backup document has no payload".to_string());
    };
    let backup_data = decode_backup(payload).map_err(|e| format!("Decode error: {e}"))?;
    validate_backup(&backup_data)?;

    // Safety pre-restore snapshot
    backup_database_with_prefix(state, "pre_restore").await?;

    let chats = backup_data
        .get("chats")
        .and_then(|v| v.as_object())
        .ok_or_else(|| "Invalid chats map".to_string())?;

    for (cid, sections) in chats {
        let Some(sec_obj) = sections.as_object() else { continue };
        for sec in ALLOWED_TOP_SECTIONS {
            let col_path = format!("chats/{cid}/{sec}");
            let target_docs = sec_obj
                .get(*sec)
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            let existing = state.db.list_collection(&col_path).await.unwrap_or_default();

            for (doc_id, fields) in &target_docs {
                if let Err(e) = state
                    .db
                    .set_doc(&format!("{col_path}/{doc_id}"), fields.clone(), false)
                    .await
                {
                    error!("Restore set_doc failed for {col_path}/{doc_id}: {e}");
                }
            }
            for (old_id, _) in existing {
                if !target_docs.contains_key(&old_id) {
                    if let Err(e) = state.db.delete_doc(&format!("{col_path}/{old_id}")).await {
                        error!("Restore delete_doc failed for {col_path}/{old_id}: {e}");
                    }
                }
            }
        }
    }

    state.user_mgr.discard_user_cache().await;
    state.bank_cache.clear();
    info!("Database restored from {backup_id}");
    Ok(())
}

pub async fn backup_database_task(state: Arc<AppState>) {
    info!("💾 Automatic database backup worker started.");
    let startup_wait = if state.db.is_local() { 300 } else { 1800 };
    tokio::time::sleep(Duration::from_secs(startup_wait)).await;
    let mut last_failure_at: f64 = 0.0;
    loop {
        let min_interval = if state.db.is_local() {
            BACKUP_INTERVAL_LOCAL_SECS
        } else {
            BACKUP_INTERVAL_REMOTE_SECS
        };
        let now = now_secs();
        if last_failure_at == 0.0 || now - last_failure_at >= BACKUP_FAILURE_COOLDOWN_SECS {
            if let Ok(backups) = state.db.list_collection(BACKUP_COLLECTION).await {
                let latest = backups
                    .iter()
                    .filter_map(|(_, d)| d.get("timestamp").and_then(|v| v.as_f64()))
                    .fold(0.0_f64, f64::max);
                if now - latest >= min_interval {
                    match backup_database(&state).await {
                        Ok(id) => {
                            last_failure_at = 0.0;
                            info!("Auto backup created: {id}");
                        }
                        Err(e) => {
                            last_failure_at = now_secs();
                            error!("Auto backup skipped/failed (cooling down 24h): {e}");
                        }
                    }
                }
            } else {
                last_failure_at = now_secs();
            }
        }
        tokio::time::sleep(Duration::from_secs(21_600)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_validate_backup() {
        let sample = json!({
            "version": 2,
            "timestamp": 1700000000,
            "datetime": "2023-11-14 22:13:20",
            "chats": {
                "-100123": {
                    "users": { "42": { "balance": 1000, "bank_deposit": 500 } },
                    "banks": {},
                    "clans": {}
                }
            }
        });
        validate_backup(&sample).expect("valid");
        let encoded = encode_backup(&sample).unwrap();
        let decoded = decode_backup(&encoded).unwrap();
        assert_eq!(decoded["chats"]["-100123"]["users"]["42"]["balance"], 1000);
    }

    #[tokio::test]
    #[ignore = "Live read-only verification that real Python backups in Firestore decode and validate in Rust"]
    async fn live_firestore_backup_decode_check() {
        use kazik_db::{Database, FirestoreRestDb};
        let key_path = std::env::var("FIREBASE_KEY_PATH").unwrap_or_else(|_| {
            ["../../../firebase-key.json", "../../firebase-key.json", "firebase-key.json"]
                .into_iter()
                .find(|p| std::path::Path::new(p).exists())
                .unwrap_or("firebase-key.json")
                .to_string()
        });
        let db = if let Ok(raw) = std::env::var("FIREBASE_JSON") {
            FirestoreRestDb::from_json_str(&raw).expect("FIREBASE_JSON invalid")
        } else {
            FirestoreRestDb::from_key_file(&key_path).expect("firebase-key.json read failed")
        };
        let mut docs = db.list_collection(BACKUP_COLLECTION).await.expect("list backups failed");
        docs.sort_by_key(|(_, d)| -d.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(0));
        let (bid, doc) = docs.into_iter().next().expect("no backups found in Firestore");
        let payload = doc
            .get("payload")
            .and_then(|v| v.as_str())
            .expect("backup document missing payload string");
        let decoded = decode_backup(payload).expect("decode real Firestore backup failed");
        validate_backup(&decoded).expect("validate real Firestore backup failed");
        let chats = decoded["chats"].as_object().map(|m| m.len()).unwrap_or(0);
        let users: usize = decoded["chats"]
            .as_object()
            .map(|m| {
                m.values()
                    .filter_map(|c| c.get("users").and_then(|u| u.as_object()).map(|o| o.len()))
                    .sum()
            })
            .unwrap_or(0);
        println!("LIVE_BACKUP_DECODE_OK id={bid} chats={chats} users={users}");
    }
}
