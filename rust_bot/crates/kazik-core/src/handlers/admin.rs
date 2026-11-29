use kazik_db::user_manager::now_secs;
use kazik_tg::{BotClient, ChatPermissions, Message};
use serde_json::{json, Value};

use crate::escape::escape_html;
use crate::log_system::log_action;
use crate::state::AppState;

fn is_creator(state: &AppState, user_id: i64) -> bool {
    state.config.creator_ids.contains(&user_id)
}

pub async fn cmd_secret_ban(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        return;
    }
    let Some(reply) = &message.reply_to_message else { return };
    let Some(target) = &reply.from else { return };
    let chat_id = message.chat.id;

    match bot.ban_chat_member(chat_id, target.id, None).await {
        Ok(_) => {
            let _ = bot
                .send_html(
                    chat_id,
                    format!(
                        "🔨 <b>Пользователь {}</b> исключён из чата по приказу Создателя!",
                        escape_html(&target.full_name())
                    ),
                )
                .await;
            log_action(
                state,
                format!(
                    "🔨 <b>Скрытный бан (!!!ban):</b> {} ({}) забанил {} ({}) в чате {chat_id}",
                    user.full_name(),
                    user.id,
                    target.full_name(),
                    target.id
                ),
            );
        }
        Err(e) => {
            let _ = bot.send_html(chat_id, format!("Не удалось забанить: {e}")).await;
        }
    }
}

pub async fn cmd_secret_wipe(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        return;
    }
    let Some(reply) = &message.reply_to_message else { return };
    let Some(target) = &reply.from else { return };
    let chat_id = message.chat.id;
    let _ = state
        .user_mgr
        .wipe_user_data(chat_id, target.id, None)
        .await;
    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🧹 <b>Данные игрока {}</b> полностью обнулены (вайп)!",
                escape_html(&target.full_name())
            ),
        )
        .await;
    log_action(
        state,
        format!(
            "🧹 <b>Полный вайп игрока (!!!wipe):</b> {} ({}) обнулил данные {} ({}) в чате {chat_id}",
            user.full_name(),
            user.id,
            target.full_name(),
            target.id
        ),
    );
}

pub async fn cmd_mute(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        return;
    }
    let chat_id = message.chat.id;
    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Ответьте на сообщение нарушителя, чтобы замутить.")
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };

    let tokens: Vec<&str> = raw_args.split_whitespace().collect();
    let minutes = tokens.first().and_then(|s| s.parse::<i64>().ok()).unwrap_or(15);
    if !(1..=43_200).contains(&minutes) {
        let _ = bot
            .send_html(chat_id, "❌ Длительность мута должна быть от 1 до 43 200 минут (30 дней).")
            .await;
        return;
    }
    let reason = if tokens.len() > 1 {
        tokens[1..].join(" ")
    } else {
        "без причины".to_string()
    };
    let until_ts = (now_secs() as i64) + minutes * 60;
    let perms = ChatPermissions {
        can_send_messages: Some(false),
        ..Default::default()
    };

    match bot.restrict_chat_member(chat_id, target.id, perms, Some(until_ts)).await {
        Ok(_) => {
            let _ = bot
                .send_html(
                    chat_id,
                    format!(
                        "🔇 <b>{}</b> получает мут на <b>{minutes} мин.</b>\nПричина: {}",
                        escape_html(&target.full_name()),
                        escape_html(&reason)
                    ),
                )
                .await;
            log_action(
                state,
                format!(
                    "🔇 <b>Мут (!мут):</b> {} ({}) замутил {} ({}) на {minutes} мин. Причина: {} в чате {chat_id}",
                    escape_html(&user.full_name()),
                    user.id,
                    escape_html(&target.full_name()),
                    target.id,
                    escape_html(&reason)
                ),
            );
        }
        Err(e) => {
            let _ = bot.send_html(chat_id, format!("Не удалось замутить: {e}")).await;
        }
    }
}

pub async fn cmd_unmute(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        return;
    }
    let chat_id = message.chat.id;
    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Ответьте на сообщение пользователя, чтобы снять мут.")
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };
    let perms = ChatPermissions {
        can_send_messages: Some(true),
        can_send_audios: Some(true),
        can_send_documents: Some(true),
        can_send_photos: Some(true),
        can_send_videos: Some(true),
        can_send_video_notes: Some(true),
        can_send_voice_notes: Some(true),
        can_send_polls: Some(true),
        can_send_other_messages: Some(true),
        can_add_web_page_previews: Some(true),
    };
    match bot.restrict_chat_member(chat_id, target.id, perms, None).await {
        Ok(_) => {
            let _ = bot
                .send_html(
                    chat_id,
                    format!("🔊 <b>{}</b> теперь может говорить!", escape_html(&target.full_name())),
                )
                .await;
            log_action(
                state,
                format!(
                    "🔊 <b>Размут (!размут):</b> {} ({}) размутил {} ({}) в чате {chat_id}",
                    user.full_name(),
                    user.id,
                    target.full_name(),
                    target.id
                ),
            );
        }
        Err(e) => {
            let _ = bot.send_html(chat_id, format!("Не удалось размутить: {e}")).await;
        }
    }
}

pub async fn cmd_warn(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        return;
    }
    let chat_id = message.chat.id;
    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Ответьте на сообщение нарушителя для выдачи варна.")
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };
    let reason = if raw_args.trim().is_empty() {
        "Нарушение правил".to_string()
    } else {
        raw_args.trim().to_string()
    };

    let Ok(u_data) = state
        .user_mgr
        .get_user_data(chat_id, target.id, Some(&target.full_name()), target.username.as_deref())
        .await
    else {
        return;
    };
    let mut warns = u_data
        .get("warns")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    warns.push(json!({
        "reason": reason,
        "time": now_secs() as i64,
        "by": user.id,
    }));
    let warn_count = warns.len();
    let _ = state
        .user_mgr
        .update_user_field(chat_id, target.id, "warns", Value::Array(warns))
        .await;

    if warn_count >= 3 {
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "🚫 <b>{}</b> получил(а) 3-е предупреждение ({warn_count}/3) и был(а) забанен(а)!",
                    escape_html(&target.full_name())
                ),
            )
            .await;
        let _ = state
            .user_mgr
            .update_user_field(chat_id, target.id, "is_banned", json!(true))
            .await;
        let _ = bot.ban_chat_member(chat_id, target.id, None).await;
        log_action(
            state,
            format!(
                "⚠️🚫 <b>Варн и Бан (3/3):</b> {} ({}) выдал последний варн {} ({}). Причина: {reason} в чате {chat_id}",
                user.full_name(),
                user.id,
                target.full_name(),
                target.id
            ),
        );
    } else {
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "⚠️ <b>{}</b> получил(а) предупреждение (<b>{warn_count}/3</b>).\nПричина: {}",
                    escape_html(&target.full_name()),
                    escape_html(&reason)
                ),
            )
            .await;
        log_action(
            state,
            format!(
                "⚠️ <b>Варн ({warn_count}/3):</b> {} ({}) выдал варн {} ({}). Причина: {reason} в чате {chat_id}",
                user.full_name(),
                user.id,
                target.full_name(),
                target.id
            ),
        );
    }
}

pub async fn cmd_unwarn(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        return;
    }
    let chat_id = message.chat.id;
    let Some(reply) = &message.reply_to_message else { return };
    let Some(target) = &reply.from else { return };
    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, target.id, None, None).await else {
        return;
    };
    let mut warns = u_data
        .get("warns")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if warns.is_empty() {
        let _ = bot
            .send_html(
                chat_id,
                format!("У <b>{}</b> нет предупреждений.", escape_html(&target.full_name())),
            )
            .await;
        return;
    }
    warns.pop();
    let left = warns.len();
    let _ = state
        .user_mgr
        .update_user_field(chat_id, target.id, "warns", Value::Array(warns))
        .await;
    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🧼 С <b>{}</b> снято 1 предупреждение. Осталось: {left}/3",
                escape_html(&target.full_name())
            ),
        )
        .await;
    log_action(
        state,
        format!(
            "🧼 <b>Снятие варна (!снять варн):</b> {} ({}) снял варн с {} ({}) в чате {chat_id}",
            user.full_name(),
            user.id,
            target.full_name(),
            target.id
        ),
    );
}
