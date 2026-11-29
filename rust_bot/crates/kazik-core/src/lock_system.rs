use serde_json::{json, Value};

use crate::state::AppState;

pub async fn get_locked_chats(state: &AppState) -> Vec<i64> {
    {
        let guard = state.locked_chats_cache.lock().await;
        if let Some(list) = &*guard {
            return list.clone();
        }
    }
    let mut out = Vec::new();
    match state.db.get_doc("bot_settings/locked").await {
        Ok(Some(doc)) => {
            if let Some(arr) = doc.get("chats").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(cid) = item.as_i64().or_else(|| item.as_str().and_then(|s| s.parse().ok())) {
                        if !out.contains(&cid) {
                            out.push(cid);
                        }
                    }
                }
            }
            *state.locked_chats_cache.lock().await = Some(out.clone());
        }
        Ok(None) => {
            *state.locked_chats_cache.lock().await = Some(out.clone());
        }
        Err(e) => {
            tracing::warn!("get_locked_chats DB error (not caching): {e}");
        }
    }
    out
}

pub async fn toggle_lock(state: &AppState, chat_id: i64) -> bool {
    let mut locked = get_locked_chats(state).await;
    let enabled = if let Some(pos) = locked.iter().position(|&c| c == chat_id) {
        locked.remove(pos);
        false
    } else {
        locked.push(chat_id);
        true
    };
    *state.locked_chats_cache.lock().await = Some(locked.clone());
    let _ = state
        .db
        .set_doc(
            "bot_settings/locked",
            json!({ "chats": Value::Array(locked.into_iter().map(|c| json!(c)).collect()) }),
            false,
        )
        .await;
    enabled
}

pub async fn remove_lock(state: &AppState, chat_id: i64) -> bool {
    let mut locked = get_locked_chats(state).await;
    if let Some(pos) = locked.iter().position(|&c| c == chat_id) {
        locked.remove(pos);
        *state.locked_chats_cache.lock().await = Some(locked.clone());
        let _ = state
            .db
            .set_doc(
                "bot_settings/locked",
                json!({ "chats": Value::Array(locked.into_iter().map(|c| json!(c)).collect()) }),
                false,
            )
            .await;
        return true;
    }
    false
}
