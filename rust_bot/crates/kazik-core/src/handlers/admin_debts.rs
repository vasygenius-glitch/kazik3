use kazik_tg::{BotClient, Message};
use serde_json::{json, Map, Value};

use crate::escape::escape_html;
use crate::handlers::bank::{create_or_update_bank, get_bank_info, invalidate_bank_cache};
use crate::state::AppState;
use crate::utils::format_spaces;

fn is_creator(state: &AppState, user_id: i64) -> bool {
    state.config.creator_ids.contains(&user_id)
}

fn require_reply_target<'a>(message: &'a Message) -> Option<&'a kazik_tg::User> {
    message
        .reply_to_message
        .as_ref()
        .and_then(|r| r.from.as_ref())
}

pub async fn cmd_add_bank_debt(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(target) = require_reply_target(message) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение игрока: <code>/add_bank_debt [сумма]</code>").await;
        return;
    };
    let Some(amount) = raw_args.split_whitespace().next().and_then(|s| s.parse::<i64>().ok()).filter(|&n| n > 0) else {
        let _ = bot.send_html(chat_id, "Укажите сумму: <code>/add_bank_debt [сумма]</code>").await;
        return;
    };

    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, target.id, Some(&target.full_name()), None).await else { return };
    let mut debts = u_data.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let key = "bank_0_0_0_0".to_string();
    let prev = debts.get(&key).and_then(|v| v.as_i64()).unwrap_or(0);
    debts.insert(key, json!(prev + amount));
    let _ = state.user_mgr.update_user_field(chat_id, target.id, "debts", Value::Object(debts)).await;
    let _ = state.user_mgr.flush_user_cache_immediately(chat_id, target.id).await;
    let _ = bot.send_html(chat_id, format!("🏦 Игроку <b>{}</b> добавлен банковский долг <b>{}</b> сыр.", escape_html(&target.full_name()), format_spaces(amount))).await;
}

pub async fn cmd_add_user_debt(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(target) = require_reply_target(message) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение игрока: <code>/add_user_debt [сумма] [ID_кредитора]</code>").await;
        return;
    };
    let parts: Vec<&str> = raw_args.split_whitespace().collect();
    let Some(amount) = parts.first().and_then(|s| s.parse::<i64>().ok()).filter(|&n| n > 0) else {
        let _ = bot.send_html(chat_id, "Укажите сумму: <code>/add_user_debt [сумма] [ID_кредитора]</code>").await;
        return;
    };
    let creditor_id = parts.get(1).and_then(|s| s.parse::<i64>().ok()).unwrap_or(user.id);
    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, target.id, Some(&target.full_name()), None).await else { return };
    let mut debts = u_data.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let key = creditor_id.to_string();
    let prev = debts.get(&key).and_then(|v| v.as_i64()).unwrap_or(0);
    debts.insert(key, json!(prev + amount));
    let _ = state.user_mgr.update_user_field(chat_id, target.id, "debts", Value::Object(debts)).await;
    let _ = state.user_mgr.flush_user_cache_immediately(chat_id, target.id).await;
    let _ = bot.send_html(chat_id, format!("👤 Игроку <b>{}</b> добавлен долг пользователю (ID: <code>{creditor_id}</code>) на сумму <b>{}</b> сыр.", escape_html(&target.full_name()), format_spaces(amount))).await;
}

pub async fn cmd_clear_debts(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(target) = require_reply_target(message) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение игрока: <code>/clear_debts</code>").await;
        return;
    };
    let _ = state.user_mgr.update_user_field(chat_id, target.id, "debts", json!({})).await;
    let _ = state.user_mgr.flush_user_cache_immediately(chat_id, target.id).await;
    let _ = bot.send_html(chat_id, format!("🧹 Все долги игрока <b>{}</b> успешно прощены!", escape_html(&target.full_name()))).await;
}

pub async fn cmd_del_bank_debt(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(target) = require_reply_target(message) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение игрока.").await;
        return;
    };
    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, target.id, None, None).await else { return };
    let mut debts = u_data.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let keys_to_del: Vec<String> = debts.keys().filter(|k| k.starts_with("bank_")).cloned().collect();
    if keys_to_del.is_empty() {
        let _ = bot.send_html(chat_id, "У игрока нет банковских долгов.").await;
        return;
    }
    for k in keys_to_del {
        debts.remove(&k);
    }
    let _ = state.user_mgr.update_user_field(chat_id, target.id, "debts", Value::Object(debts)).await;
    let _ = state.user_mgr.flush_user_cache_immediately(chat_id, target.id).await;
    let _ = bot.send_html(chat_id, format!("🗑 Банковские долги игрока <b>{}</b> удалены!", escape_html(&target.full_name()))).await;
}

pub async fn cmd_del_user_debt(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(target) = require_reply_target(message) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение игрока.").await;
        return;
    };
    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, target.id, None, None).await else { return };
    let mut debts = u_data.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let spec_cred = raw_args.split_whitespace().next().unwrap_or("");
    let keys_to_del: Vec<String> = if !spec_cred.is_empty() {
        vec![spec_cred.to_string()]
    } else {
        debts.keys().filter(|k| !k.starts_with("bank_")).cloned().collect()
    };
    let mut removed = false;
    for k in keys_to_del {
        if debts.remove(&k).is_some() {
            removed = true;
        }
    }
    if removed {
        let _ = state.user_mgr.update_user_field(chat_id, target.id, "debts", Value::Object(debts)).await;
        let _ = state.user_mgr.flush_user_cache_immediately(chat_id, target.id).await;
        let _ = bot.send_html(chat_id, format!("🗑 Долги пользователям у <b>{}</b> удалены!", escape_html(&target.full_name()))).await;
    } else {
        let _ = bot.send_html(chat_id, "Долги указанного типа не найдены.").await;
    }
}

pub async fn cmd_set_bank_debt(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(target) = require_reply_target(message) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение игрока: <code>/set_bank_debt [сумма]</code>").await;
        return;
    };
    let Some(amount) = raw_args.split_whitespace().next().and_then(|s| s.parse::<i64>().ok()).filter(|&n| n >= 0) else {
        let _ = bot.send_html(chat_id, "Укажите корректную сумму: <code>/set_bank_debt [сумма]</code>").await;
        return;
    };
    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, target.id, None, None).await else { return };
    let mut debts = u_data.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let old_keys: Vec<String> = debts.keys().filter(|k| k.starts_with("bank_")).cloned().collect();
    for k in old_keys { debts.remove(&k); }
    if amount > 0 {
        debts.insert("bank_0_0_0_0".to_string(), json!(amount));
    }
    let _ = state.user_mgr.update_user_field(chat_id, target.id, "debts", Value::Object(debts)).await;
    let _ = state.user_mgr.flush_user_cache_immediately(chat_id, target.id).await;
    let _ = bot.send_html(chat_id, format!("🏦 Банковский долг игрока <b>{}</b> установлен на <b>{}</b> сыр.", escape_html(&target.full_name()), format_spaces(amount))).await;
}

pub async fn cmd_set_user_debt(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(target) = require_reply_target(message) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение игрока: <code>/set_user_debt [сумма] [ID_кредитора]</code>").await;
        return;
    };
    let parts: Vec<&str> = raw_args.split_whitespace().collect();
    let Some(amount) = parts.first().and_then(|s| s.parse::<i64>().ok()).filter(|&n| n >= 0) else {
        let _ = bot.send_html(chat_id, "Укажите сумму: <code>/set_user_debt [сумма] [ID_кредитора]</code>").await;
        return;
    };
    let creditor_id = parts.get(1).and_then(|s| s.parse::<i64>().ok()).unwrap_or(user.id).to_string();
    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, target.id, None, None).await else { return };
    let mut debts = u_data.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    if amount > 0 {
        debts.insert(creditor_id.clone(), json!(amount));
    } else {
        debts.remove(&creditor_id);
    }
    let _ = state.user_mgr.update_user_field(chat_id, target.id, "debts", Value::Object(debts)).await;
    let _ = state.user_mgr.flush_user_cache_immediately(chat_id, target.id).await;
    let _ = bot.send_html(chat_id, format!("👤 Долг игрока <b>{}</b> пользователю (ID: <code>{creditor_id}</code>) установлен на <b>{}</b> сыр.", escape_html(&target.full_name()), format_spaces(amount))).await;
}

pub async fn cmd_add_bank_cap(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(target) = require_reply_target(message) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение банкира: <code>/add_bank_cap [сумма]</code>").await;
        return;
    };
    let Some(amount) = raw_args.split_whitespace().next().and_then(|s| s.parse::<i64>().ok()) else {
        let _ = bot.send_html(chat_id, "Укажите сумму: <code>/add_bank_cap [сумма]</code>").await;
        return;
    };
    let bid_str = target.id.to_string();
    let Some(b_info) = get_bank_info(state, chat_id, &bid_str).await else {
        let _ = bot.send_html(chat_id, format!("❌ У игрока <b>{}</b> нет своего банка!", escape_html(&target.full_name()))).await;
        return;
    };
    let old_cap = b_info.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    let new_cap = (old_cap + amount).max(0);
    let mut fields = Map::new();
    fields.insert("capital".into(), json!(new_cap));
    let _ = create_or_update_bank(state, chat_id, target.id, fields).await;
    invalidate_bank_cache(state, chat_id, Some(target.id), b_info.get("name").and_then(|v| v.as_str()));
    let b_name = b_info.get("name").and_then(|v| v.as_str()).unwrap_or("Банк");
    let _ = bot.send_html(
        chat_id,
        format!(
            "🏦 Капитал банка <b>«{}»</b> изменён на {:+} сыр.\n💰 Новый капитал: <b>{}</b> сыр.",
            escape_html(b_name),
            amount,
            format_spaces(new_cap)
        ),
    ).await;
}

pub async fn cmd_view_debts(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(target) = require_reply_target(message) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение игрока.").await;
        return;
    };
    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, target.id, None, None).await else { return };
    let debts = u_data.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    if debts.is_empty() {
        let _ = bot.send_html(chat_id, format!("✅ У игрока <b>{}</b> нет долгов.", escape_html(&target.full_name()))).await;
        return;
    }
    let mut lines = vec![format!("📋 <b>Долги игрока {}:</b>", escape_html(&target.full_name()))];
    for (k, v) in debts {
        let val = v.as_i64().unwrap_or(0);
        if k.starts_with("bank_") {
            lines.push(format!("• 🏦 Банк (<code>{k}</code>): <b>{}</b> сыр.", format_spaces(val)));
        } else {
            lines.push(format!("• 👤 Игроку ID <code>{k}</code>: <b>{}</b> сыр.", format_spaces(val)));
        }
    }
    let _ = bot.send_html(chat_id, lines.join("\n")).await;
}
