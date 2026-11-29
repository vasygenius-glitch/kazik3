use kazik_tg::Message;

use crate::diseases::get_active_diseases;
use crate::handlers::chat_stats;
use crate::state::AppState;
use crate::utils::is_valid_command;

pub async fn handle_catch_all(state: &AppState, message: &Message) {
    if !message.chat.is_group() {
        return;
    }
    let text = message.content_text();
    let media_type = if message.photo.is_some() {
        "[Фото] "
    } else if message.video.is_some() {
        "[Видео] "
    } else if message.document.is_some() {
        "[Документ] "
    } else if message.voice.is_some() {
        "[Голосовое] "
    } else if message.audio.is_some() {
        "[Аудио] "
    } else {
        ""
    };
    let full_text = format!("{media_type}{text}");
    if full_text.trim().is_empty() {
        return;
    }
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;

    chat_stats::record_chat_message(state, chat_id, user_id, &user.full_name(), user.is_bot);

    if !is_valid_command(text) && message.reply_to_message.is_none() {
        return;
    }

    if let Ok(u_data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, None, None)
        .await
    {
        let has_lice_field = u_data
            .get("diseases")
            .and_then(|v| v.as_object())
            .is_some_and(|m| m.contains_key("lice"));
        if has_lice_field {
            let active = get_active_diseases(
                &state.db,
                &state.cache,
                &state.user_mgr,
                chat_id,
                user_id,
                Some(&u_data),
            )
            .await;
            if active.iter().any(|d| d == "lice")
                && u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) >= 10
            {
                let _ = state
                    .user_mgr
                    .update_user_balance(chat_id, user_id, -10, None)
                    .await;
            }
        }
    }
}
