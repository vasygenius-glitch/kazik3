use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kazik_db::user_manager::now_secs;
use kazik_tg::SendMessageParams;
use serde_json::{json, Value};
use tracing::{error, info, warn};

use crate::log_system::{get_log_chat_id, log_action};
use crate::state::AppState;
use crate::utils::format_spaces;

pub const NEGATIVE_BALANCE_ALERT_THRESHOLD: i64 = -500_000;
static PENDING_ALERTS: AtomicBool = AtomicBool::new(true);

pub async fn log_transaction(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    amount: i64,
    tx_type: &str,
    reason: &str,
    details: Option<Value>,
) {
    let ts = now_secs();
    let doc_id = format!("{}_{user_id}_{tx_type}", (ts * 1000.0) as i64);
    let data = json!({
        "timestamp": ts,
        "chat_id": chat_id,
        "user_id": user_id,
        "amount": amount,
        "type": tx_type,
        "reason": reason,
        "details": details.unwrap_or_else(|| json!({})),
    });
    if let Err(e) = state
        .db
        .set_doc(&format!("admin_transactions/{doc_id}"), data, false)
        .await
    {
        error!("Failed to log transaction to DB: {e}");
    }
    log_action(
        state,
        format!(
            "📊 <b>[{tx_type}]</b> Chat: <code>{chat_id}</code> | User: <code>{user_id}</code> | Sum: <code>{}</code> | {reason}",
            format_spaces(amount)
        ),
    );
}

pub async fn check_balance_alert(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    new_balance: i64,
    action: &str,
) {
    if new_balance >= NEGATIVE_BALANCE_ALERT_THRESHOLD {
        return;
    }
    let alert_id = format!("neg_{chat_id}_{user_id}_{}", now_secs() as i64);
    let alert_data = json!({
        "type": "negative_balance",
        "chat_id": chat_id,
        "user_id": user_id,
        "balance": new_balance,
        "action": action,
        "timestamp": now_secs(),
        "sent": false,
    });
    if let Err(e) = state
        .db
        .set_doc(&format!("admin_alerts/{alert_id}"), alert_data, false)
        .await
    {
        error!("Failed to queue alert: {e}");
    } else {
        PENDING_ALERTS.store(true, Ordering::Relaxed);
    }
}

pub async fn admin_alert_worker(state: Arc<AppState>) {
    info!("🛡️ Admin Alert Worker started.");
    let mut last_full_poll = Instant::now() - Duration::from_secs(1800);
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let has_pending = PENDING_ALERTS.load(Ordering::Relaxed);
        let periodic_due = last_full_poll.elapsed() >= Duration::from_secs(1800);
        if !has_pending && !periodic_due {
            continue;
        }
        let Ok(docs) = state.db.list_collection("admin_alerts").await else {
            continue;
        };
        last_full_poll = Instant::now();
        let mut had_unsent = false;
        for (doc_id, data) in docs {
            if data.get("sent").and_then(|v| v.as_bool()).unwrap_or(false) {
                continue;
            }
            had_unsent = true;
            let a_type = data.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let msg_text = if a_type == "negative_balance" {
                let cid = data.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
                let uid = data.get("user_id").and_then(|v| v.as_i64()).unwrap_or(0);
                let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
                let act = data.get("action").and_then(|v| v.as_str()).unwrap_or("unknown");
                format!(
                    "🚨 <b>АНОМАЛИЯ БАЛАНСА (ОТРИЦАТЕЛЬНЫЙ БАЛАНС)</b> 🚨\n\n\
                     👤 Игрок: <code>{uid}</code>\n\
                     💬 Чат: <code>{cid}</code>\n\
                     💰 Баланс: <b>{}</b> сыр.\n\
                     ⚙️ Действие: <code>{act}</code>\n\n\
                     <i>Проверьте профиль игрока в /admin!</i>",
                    format_spaces(bal)
                )
            } else {
                continue;
            };

            let target = get_log_chat_id(&state)
                .await
                .unwrap_or(state.config.creator_id);
            if target != 0 {
                if let Err(e) = state
                    .bot
                    .send_message(SendMessageParams::new(target, msg_text))
                    .await
                {
                    warn!("Admin alert send error: {e}");
                }
            }
            let mut fields = serde_json::Map::new();
            fields.insert("sent".into(), json!(true));
            let _ = state
                .db
                .update_doc(&format!("admin_alerts/{doc_id}"), fields)
                .await;
        }
        if !had_unsent {
            PENDING_ALERTS.store(false, Ordering::Relaxed);
        }
    }
}
