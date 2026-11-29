use kazik_tg::{BotClient, Message};
use serde_json::{json, Value};

use crate::escape::escape_html;
use crate::state::AppState;

async fn set_chat_judge(state: &AppState, chat_id: i64, user_id: Option<i64>) {
    let path = format!("chats/{chat_id}");
    let val = match user_id {
        Some(uid) => json!(uid),
        None => Value::Null,
    };
    let _ = state
        .db
        .set_doc(&path, json!({ "judge_id": val }), true)
        .await;
}

async fn get_chat_judge(state: &AppState, chat_id: i64) -> Option<i64> {
    let path = format!("chats/{chat_id}");
    state
        .db
        .get_doc(&path)
        .await
        .ok()
        .flatten()
        .and_then(|d| d.get("judge_id").and_then(|v| v.as_i64()))
}

pub async fn cmd_set_judge(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id && !state.config.creator_ids.contains(&user.id) {
        let _ = bot
            .send_html(message.chat.id, "Только Создатель бота может назначать судью.")
            .await;
        return;
    }
    let Some(rep) = &message.reply_to_message else {
        let _ = bot
            .send_html(
                message.chat.id,
                "Ответьте на сообщение пользователя, которого хотите назначить судьей.",
            )
            .await;
        return;
    };
    let Some(target) = &rep.from else { return };
    if target.is_bot {
        let _ = bot
            .send_html(message.chat.id, "Бот не может быть судьей.")
            .await;
        return;
    }
    set_chat_judge(state, message.chat.id, Some(target.id)).await;
    let _ = bot
        .send_html(
            message.chat.id,
            format!(
                "👨‍⚖️ Пользователь <b>{}</b> назначен официальным судьей этого чата!",
                escape_html(&target.full_name())
            ),
        )
        .await;
}

pub async fn cmd_remove_judge(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id && !state.config.creator_ids.contains(&user.id) {
        let _ = bot
            .send_html(message.chat.id, "Только Создатель бота может снимать судью.")
            .await;
        return;
    }
    set_chat_judge(state, message.chat.id, None).await;
    let _ = bot
        .send_html(
            message.chat.id,
            "👨‍⚖️ Текущий судья чата был отстранен от своих обязанностей!",
        )
        .await;
}

pub async fn cmd_sue(bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let Some(rep) = &message.reply_to_message else {
        let _ = bot
            .send_html(
                message.chat.id,
                "Ответьте на сообщение пользователя, на которого хотите подать в суд.",
            )
            .await;
        return;
    };
    let Some(target) = &rep.from else { return };
    if user.id == target.id {
        let _ = bot
            .send_html(message.chat.id, "Вы не можете подать в суд на самого себя.")
            .await;
        return;
    }
    if target.is_bot {
        let _ = bot
            .send_html(message.chat.id, "Нельзя судить бота.")
            .await;
        return;
    }
    let reason = if raw_args.trim().is_empty() {
        "Причина не указана".to_string()
    } else {
        escape_html(raw_args.trim())
    };
    let text = format!(
        "⚖️ <b>ИСК ПОДАН!</b> ⚖️\n\n\
         <b>Истец:</b> {}\n\
         <b>Ответчик:</b> {}\n\n\
         <b>Обвинение:</b> <i>{reason}</i>\n\n\
         <i>Ожидаем решения судьи. Судья может использовать команду <code>/judge [реплай на ответчика] [штраф]</code>, чтобы вынести приговор.</i>",
        escape_html(&user.full_name()),
        escape_html(&target.full_name())
    );
    let _ = bot.send_html(message.chat.id, text).await;
}

pub async fn cmd_judge(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let is_creator =
        user.id == state.config.creator_id || state.config.creator_ids.contains(&user.id);
    let judge_id = get_chat_judge(state, chat_id).await;
    let mut is_judge = is_creator || judge_id == Some(user.id);

    if !is_judge {
        if let Ok(member) = bot.get_chat_member(chat_id, user.id).await {
            if matches!(member.status.as_str(), "creator" | "administrator") {
                is_judge = true;
            }
        }
    }
    if !is_judge {
        let _ = bot
            .send_html(chat_id, "Вы не являетесь судьей или администратором в этом чате.")
            .await;
        return;
    }

    let Some(rep) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Ответьте на сообщение подсудимого, чтобы вынести приговор.")
            .await;
        return;
    };
    let Some(target) = &rep.from else { return };
    if target.id == user.id {
        let _ = bot
            .send_html(chat_id, "Судья не может осудить самого себя.")
            .await;
        return;
    }
    if target.is_bot {
        let _ = bot.send_html(chat_id, "Нельзя судить бота.").await;
        return;
    }
    if target.id == state.config.creator_id || state.config.creator_ids.contains(&target.id) {
        let _ = bot.send_html(chat_id, "🛡 Создатель неприкосновенен для суда.").await;
        return;
    }

    let Some(last_arg) = raw_args.split_whitespace().last() else {
        let _ = bot
            .send_html(chat_id, "Укажите сумму штрафа: <code>/judge [штраф]</code>")
            .await;
        return;
    };
    let Ok(fine) = last_arg.parse::<i64>() else {
        let _ = bot
            .send_html(chat_id, "Сумма штрафа должна быть числом.")
            .await;
        return;
    };
    if fine <= 0 {
        return;
    }

    let mut actual_fine = fine;
    let res = state
        .user_mgr
        .update_user_balance(chat_id, target.id, -fine, Some(0))
        .await;
    if !matches!(res, Ok(Some(_))) {
        if let Ok(def_data) = state.user_mgr.get_user_data(chat_id, target.id, None, None).await {
            actual_fine = def_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
            if actual_fine > 0 {
                let _ = state
                    .user_mgr
                    .update_user_balance(chat_id, target.id, -actual_fine, Some(0))
                    .await;
            }
        }
    }

    let _ = bot
        .send_html(
            chat_id,
            format!(
                "💥 <b>СУДЕБНЫЙ ПРИГОВОР!</b> 💥\n\n\
                 Судья <b>{}</b> признал виновным пользователя <b>{}</b>.\n\
                 Назначен штраф в размере <b>{actual_fine}</b> сыроежек. ⚖️",
                escape_html(&user.full_name()),
                escape_html(&target.full_name())
            ),
        )
        .await;
}
