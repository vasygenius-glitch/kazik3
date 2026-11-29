use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, Message,
    SendMessageParams,
};
use serde_json::{json, Map};

use crate::escape::escape_html;
use crate::state::AppState;

async fn build_chats_menu(state: &AppState, user_id: i64) -> (String, kazik_tg::InlineKeyboardMarkup) {
    let current_chat = state.user_mgr.load_user_primary_chat(user_id).await;
    let mut known: Map<String, serde_json::Value> = state
        .user_mgr
        .get_known_chats_cached(user_id)
        .unwrap_or_default();

    if known.is_empty() {
        if let Ok(Some(doc)) = state.db.get_doc(&format!("user_mappings/{user_id}")).await {
            if let Some(obj) = doc.get("known_chats").and_then(|v| v.as_object()) {
                known = obj.clone();
                state.user_mgr.set_known_chats_cached(user_id, known.clone());
            }
        }
    }

    let mut text = String::from("🌐 <b>Синхронизация профиля с групповыми чатами</b>\n\n");
    if let Some(cur) = current_chat {
        let title = known
            .get(&cur.to_string())
            .and_then(|v| v.get("title"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("ID: {cur}"));
        text.push_str(&format!(
            "📍 <b>Текущий активный чат:</b> «{}»\n\
             <i>Все ваши действия в ЛС (баланс, работа, инвентарь, банк, казино) синхронизированы с этим чатом.</i>\n\n",
            escape_html(&title)
        ));
    } else {
        text.push_str("⚠️ <i>У вас пока нет привязанных групп. Напишите любое сообщение в вашей группе с ботом, чтобы привязать её!</i>\n\n");
    }

    let mut kb = InlineKeyboardBuilder::new();
    let mut count = 0usize;
    if !known.is_empty() {
        text.push_str("<b>Выберите группу для синхронизации в ЛС:</b>\n");
        for (cid_str, info) in &known {
            let Ok(cid) = cid_str.parse::<i64>() else { continue };
            let title = info
                .get("title")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("Чат {cid}"));
            let icon = if Some(cid) == current_chat { "🔘" } else { "⚪️" };
            kb = kb.button(format!("{icon} {title}"), format!("sync_set_{cid}"));
            count += 1;
        }
    }
    kb = kb.button("🔄 Обновить", "sync_refresh");
    let layout = vec![1; count + 1];
    (text, kb.adjust_rows(&layout).as_markup())
}

pub async fn cmd_chats_menu(state: &AppState, bot: &BotClient, message: &Message) {
    if !message.chat.is_private() {
        return;
    }
    let Some(user) = &message.from else { return };
    let (text, markup) = build_chats_menu(state, user.id).await;
    let _ = bot
        .send_message(SendMessageParams::new(message.chat.id, text).markup(Some(markup)))
        .await;
}

pub async fn cb_pm_sync(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let user_id = cb.from.id;
    let Some(msg) = &cb.message else { return };
    if !msg.chat.is_private() {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Доступно только в ЛС бота."), true)
            .await;
        return;
    }

    if let Some(cid_str) = data.strip_prefix("sync_set_") {
        let Ok(target_cid) = cid_str.parse::<i64>() else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Ошибка ID чата."), true)
                .await;
            return;
        };
        if target_cid >= 0 {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Можно привязать только групповой чат."), true)
                .await;
            return;
        }
        let mut is_member = state
            .user_mgr
            .get_known_chats_cached(user_id)
            .is_some_and(|m| m.contains_key(&target_cid.to_string()));
        if !is_member {
            if let Ok(Some(doc)) = state.db.get_doc(&format!("user_mappings/{user_id}")).await {
                if doc
                    .get("known_chats")
                    .and_then(|v| v.as_object())
                    .is_some_and(|m| m.contains_key(&target_cid.to_string()))
                {
                    is_member = true;
                }
            }
        }
        if !is_member {
            is_member = bot
                .get_chat_member(target_cid, user_id)
                .await
                .is_ok_and(|m| !matches!(m.status.as_str(), "left" | "kicked"));
        }
        if !is_member {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⛔ Вы не состоите в этом чате!"), true)
                .await;
            return;
        }
        let _ = state
            .db
            .set_doc(
                &format!("user_mappings/{user_id}"),
                json!({
                    "primary_chat_id": target_cid,
                    "is_pinned": true,
                    "last_updated": now_secs(),
                }),
                true,
            )
            .await;
        state
            .user_mgr
            .set_user_primary_chat_cached(user_id, target_cid);
        let _ = bot
            .answer_callback_query(&cb.id, Some("✅ Чат успешно привязан к ЛС!"), true)
            .await;
    } else if data == "sync_refresh" {
        let _ = bot
            .answer_callback_query(&cb.id, Some("🔄 Обновлено"), false)
            .await;
    } else {
        return;
    }

    let (text, markup) = build_chats_menu(state, user_id).await;
    let _ = bot
        .edit_message_text(
            EditMessageTextParams::new(msg.chat.id, msg.message_id, text).markup(Some(markup)),
        )
        .await;
}
