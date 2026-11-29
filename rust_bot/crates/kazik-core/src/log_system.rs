use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use chrono::Local;
use kazik_tg::{BotClient, Message, SendMessageParams};
use regex::Regex;
use serde_json::json;
use tracing::{info, warn};

use crate::escape::escape_html;
use crate::state::AppState;
use crate::utils::format_spaces;

static SECRET_PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
static USERINFO_RE: OnceLock<Regex> = OnceLock::new();

pub fn redact_secrets(text: &str) -> String {
    let userinfo = USERINFO_RE.get_or_init(|| {
        Regex::new(r"(?i)(\b(?:https?|rediss?|mongodb(?:\+srv)?|postgres(?:ql)?)://)[^/\s@]+@")
            .unwrap()
    });
    let patterns = SECRET_PATTERNS.get_or_init(|| {
        vec![
            Regex::new(r"\b(?:gh[pousr]_|github_pat_|hf_)[A-Za-z0-9_]{16,}").unwrap(),
            Regex::new(r"\b\d{6,15}:[A-Za-z0-9_-]{30,}").unwrap(),
        ]
    });
    let mut out = userinfo.replace_all(text, "${1}[REDACTED]@").to_string();
    for re in patterns {
        out = re.replace_all(&out, "[REDACTED]").to_string();
    }
    out
}

pub fn log_message_to_file(
    chat_id: i64,
    chat_title: &str,
    user_id: i64,
    full_name: &str,
    text: &str,
) {
    let now = Local::now();
    let date_str = now.format("%Y-%m-%d").to_string();
    let time_str = now.format("%H:%M:%S").to_string();
    let dir = Path::new("logs");
    if !dir.exists() {
        let _ = std::fs::create_dir_all(dir);
    }
    let filename = dir.join(format!("chat_{chat_id}_{date_str}.txt"));
    let is_new = !filename.exists();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&filename) {
        if is_new {
            let _ = writeln!(f, "=== ИСТОРИЯ ЧАТА {chat_title} ({chat_id}) за {date_str} ===\n");
        }
        let clean_text = text.replace('\n', " ");
        let _ = writeln!(f, "[{time_str}] {full_name} ({user_id}): {clean_text}");
    }
}

pub fn log_action(state: &AppState, text: impl AsRef<str>) {
    let time_str = Local::now().format("%H:%M:%S").to_string();
    let line = format!("[{time_str}] {}", redact_secrets(text.as_ref()));
    if let Ok(mut buf) = state.log_buffer.lock() {
        buf.push(line);
        if buf.len() > 2000 {
            let drop_n = buf.len() - 2000;
            buf.drain(0..drop_n);
        }
    }
}

pub async fn get_log_chat_id(state: &AppState) -> Option<i64> {
    {
        let guard = state.log_chat_id_cache.lock().await;
        if let Some(cid) = *guard {
            return Some(cid);
        }
    }
    match state.db.get_doc("bot_settings/logchat").await {
        Ok(Some(doc)) => {
            if let Some(cid) = doc.get("chat_id").and_then(|v| v.as_i64()) {
                *state.log_chat_id_cache.lock().await = Some(cid);
                return Some(cid);
            }
        }
        Ok(None) => {}
        Err(e) => {
            warn!("get_log_chat_id DB error: {e}");
        }
    }
    None
}

pub async fn cmd_setlogchat(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !state.config.creator_ids.contains(&user.id) {
        return;
    }

    let first = raw_args.split_whitespace().next().unwrap_or("");
    let target_chat_id = if first.is_empty() {
        message.chat.id
    } else if let Ok(cid) = first.parse::<i64>() {
        cid
    } else {
        let _ = bot.send_html(message.chat.id, "❌ Неверный формат ID чата.").await;
        return;
    };

    *state.log_chat_id_cache.lock().await = Some(target_chat_id);
    let db = Arc::clone(&state.db);
    tokio::spawn(async move {
        let _ = db
            .set_doc("bot_settings/logchat", json!({ "chat_id": target_chat_id }), true)
            .await;
    });
    let _ = bot
        .send_html(
            message.chat.id,
            format!("✅ Чат {target_chat_id} успешно назначен глобальным Лог-Чатом."),
        )
        .await;
}

pub async fn flush_logs_worker(state: Arc<AppState>) {
    info!("📜 Log flusher worker started.");
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let entries = {
            let Ok(mut buf) = state.log_buffer.lock() else {
                continue;
            };
            if buf.is_empty() {
                continue;
            }
            std::mem::take(&mut *buf)
        };
        let Some(log_chat_id) = get_log_chat_id(&state).await else {
            continue;
        };
        let mut chunks: Vec<String> = Vec::new();
        let mut current = String::new();
        for entry in entries {
            for line in entry.split('\n') {
                let sep_len = if current.is_empty() { 0 } else { 1 };
                if !current.is_empty() && current.chars().count() + sep_len + line.chars().count() > 3800 {
                    chunks.push(std::mem::take(&mut current));
                }
                if !current.is_empty() {
                    current.push('\n');
                }
                if line.chars().count() > 3800 {
                    let truncated: String = line.chars().take(3790).collect();
                    current.push_str(&truncated);
                    current.push('…');
                } else {
                    current.push_str(line);
                }
            }
            if !current.is_empty() && current.chars().count() < 3790 {
                current.push('\n');
            }
        }
        if !current.trim().is_empty() {
            chunks.push(current);
        }
        for chunk_str in chunks {
            if let Err(e) = state
                .bot
                .send_message(SendMessageParams::new(
                    log_chat_id,
                    format!("📜 <b>Логи за минуту:</b>\n\n{chunk_str}"),
                ))
                .await
            {
                warn!("Failed to send logs: {e}");
            }
        }
    }
}

pub fn log_financial_transaction(
    state: &AppState,
    action_type: &str,
    sender_id: i64,
    sender_name: &str,
    sender_username: Option<&str>,
    recipient_id: i64,
    recipient_name: &str,
    recipient_username: Option<&str>,
    amount: i64,
    commission: i64,
    chat_id: i64,
    chat_title: &str,
    message_link: Option<&str>,
    sender_balance: Option<i64>,
    recipient_balance: Option<i64>,
) {
    let s_user = sender_username
        .filter(|s| !s.is_empty())
        .map(|s| format!("@{s}"))
        .unwrap_or_else(|| "нет".to_string());
    let r_user = recipient_username
        .filter(|s| !s.is_empty())
        .map(|s| format!("@{s}"))
        .unwrap_or_else(|| "нет".to_string());
    let link_html = message_link
        .filter(|s| !s.is_empty())
        .map(|l| format!(" <a href=\"{l}\">[Ссылка]</a>"))
        .unwrap_or_default();

    let mut text = match action_type {
        "pay" => format!(
            "💸 <b>[ПЕРЕВОД] /pay</b>\n\
             👤 <b>Отправитель:</b> {} (ID: <code>{sender_id}</code>, {s_user})\n\
             👥 <b>Получатель:</b> {} (ID: <code>{recipient_id}</code>, {r_user})\n\
             💰 <b>Сумма:</b> <code>{}</code> сыр.\n\
             ⚡ <b>Комиссия:</b> <code>{}</code> сыр.\n\
             📍 <b>Группа:</b> «{}» (ID: <code>{chat_id}</code>){link_html}\n",
            escape_html(sender_name),
            escape_html(recipient_name),
            format_spaces(amount),
            format_spaces(commission),
            escape_html(chat_title),
        ),
        "deposit" => format!(
            "🏦 <b>[ДЕПОЗИТ] /bank deposit</b>\n\
             👤 <b>Игрок:</b> {} (ID: <code>{sender_id}</code>, {s_user})\n\
             🏛 <b>Банкир:</b> ID <code>{recipient_id}</code>\n\
             💰 <b>Сумма пополнения:</b> <code>{}</code> сыр.\n\
             📍 <b>Группа:</b> «{}» (ID: <code>{chat_id}</code>){link_html}\n",
            escape_html(sender_name),
            format_spaces(amount),
            escape_html(chat_title),
        ),
        "withdraw" => format!(
            "💰 <b>[СНЯТИЕ] /bank withdraw</b>\n\
             👤 <b>Игрок:</b> {} (ID: <code>{sender_id}</code>, {s_user})\n\
             🏛 <b>Банкир:</b> ID <code>{recipient_id}</code>\n\
             💰 <b>Сумма снятия:</b> <code>{}</code> сыр.\n\
             📍 <b>Группа:</b> «{}» (ID: <code>{chat_id}</code>){link_html}\n",
            escape_html(sender_name),
            format_spaces(amount),
            escape_html(chat_title),
        ),
        _ => format!("🔄 Финансовая транзакция: {action_type} - {amount} сыр."),
    };

    if matches!(action_type, "pay" | "deposit" | "withdraw") {
        if let Some(sb) = sender_balance {
            let label = if action_type == "withdraw" {
                "📈 Баланс игрока после"
            } else {
                "📉 Баланс отправителя после"
            };
            text.push_str(&format!("{label}: <code>{}</code> сыр.\n", format_spaces(sb)));
        }
        if let Some(rb) = recipient_balance {
            let label = if action_type == "pay" {
                "📈 Баланс получателя после"
            } else {
                "🏛 Вклад игрока после"
            };
            text.push_str(&format!("{label}: <code>{}</code> сыр.\n", format_spaces(rb)));
        }
    }

    log_action(state, text);
}

pub fn log_trade(
    state: &AppState,
    chat_id: i64,
    chat_title: &str,
    seller_id: i64,
    seller_name: &str,
    seller_username: Option<&str>,
    buyer_id: i64,
    buyer_name: &str,
    buyer_username: Option<&str>,
    item_name: &str,
    price: i64,
) {
    let s_u = seller_username.filter(|s| !s.is_empty()).map(|s| format!("@{s}")).unwrap_or_else(|| "нет".into());
    let b_u = buyer_username.filter(|s| !s.is_empty()).map(|s| format!("@{s}")).unwrap_or_else(|| "нет".into());
    let text = format!(
        "🤝 <b>[СДЕЛКА] /deal</b>\n\
         👤 <b>Продавец:</b> {} (ID: <code>{seller_id}</code>, {s_u})\n\
         👤 <b>Покупатель:</b> {} (ID: <code>{buyer_id}</code>, {b_u})\n\
         📦 <b>Предмет:</b> <code>{}</code>\n\
         💰 <b>Цена:</b> <code>{}</code> сыр.\n\
         📍 <b>Группа:</b> «{}» (ID: <code>{chat_id}</code>)\n",
        escape_html(seller_name),
        escape_html(buyer_name),
        escape_html(item_name),
        format_spaces(price),
        escape_html(chat_title),
    );
    log_action(state, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens_and_urls() {
        let raw = "tok=123456789:ABCDEFGHIJKLmnopqrstuvwxyz123456 and gh=ghp_1234567890abcdef123456 url=postgres://user:pass@host/db";
        let red = redact_secrets(raw);
        assert!(!red.contains("ABCDEFGHIJKL"));
        assert!(!red.contains("ghp_1234567890"));
        assert!(!red.contains("user:pass"));
        assert!(red.contains("[REDACTED]"));
    }
}
