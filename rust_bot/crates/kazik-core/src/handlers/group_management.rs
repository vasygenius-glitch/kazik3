use std::sync::OnceLock;

use kazik_tg::{BotClient, Message, SendMessageParams};
use regex::Regex;
use serde_json::{json, Value};

use crate::escape::escape_html;
use crate::state::AppState;

static URL_RE: OnceLock<Regex> = OnceLock::new();

fn url_regex() -> &'static Regex {
    URL_RE.get_or_init(|| {
        Regex::new(r"(?i)(https?://\S+|www\.\S+|t\.me/\S+|@[a-zA-Z0-9_]{5,})").unwrap()
    })
}

async fn is_group_admin(
    bot: &BotClient,
    chat_id: i64,
    user_id: i64,
    creator_ids: &std::collections::HashSet<i64>,
) -> bool {
    if creator_ids.contains(&user_id) {
        return true;
    }
    match bot.get_chat_member(chat_id, user_id).await {
        Ok(m) => matches!(m.status.as_str(), "creator" | "administrator"),
        Err(_) => false,
    }
}

async fn get_chat_config(state: &AppState, chat_id: i64) -> Value {
    let key = format!("chat_cfg:{chat_id}");
    if let Some(cached) = state.cache.get(&key) {
        return cached;
    }
    let val = state
        .db
        .get_doc(&format!("chats/{chat_id}/settings/config"))
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    state.cache.set(key, val.clone(), Some(60.0));
    val
}

pub async fn check_welcome_and_moderation(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
) -> bool {
    let chat_id = message.chat.id;
    if chat_id >= 0 {
        return true;
    }

    // 1. Welcome new chat members
    if let Some(members) = &message.new_chat_members {
        let cfg = get_chat_config(state, chat_id).await;
        if let Some(welcome_template) = cfg.get("welcome_text").and_then(|v| v.as_str()) {
            if !welcome_template.trim().is_empty() {
                for m in members {
                    if m.is_bot {
                        continue;
                    }
                    let txt = welcome_template
                        .replace("{name}", &escape_html(&m.full_name()))
                        .replace("{chat}", &escape_html(message.chat.title.as_deref().unwrap_or("Чат")));
                    let _ = bot.send_html(chat_id, txt).await;
                }
            }
        }
    }

    let Some(user) = &message.from else {
        return true;
    };

    // 2. Antivoice
    let has_voice = message.voice.is_some() || message.video_note.is_some();
    if has_voice {
        let cfg = get_chat_config(state, chat_id).await;
        if cfg.get("antivoice").and_then(|v| v.as_bool()).unwrap_or(false)
            && !is_group_admin(bot, chat_id, user.id, &state.config.creator_ids).await
        {
            let _ = bot.delete_message(chat_id, message.message_id).await;
            let _ = bot
                .send_html(
                    chat_id,
                    format!(
                        "🤫 {}, голосовые и кружочки запрещены в этом чате!",
                        escape_html(&user.full_name())
                    ),
                )
                .await;
            return false;
        }
    }

    // 3. Antilink
    let text = message.content_text();
    if !text.is_empty() && url_regex().is_match(text) {
        let cfg = get_chat_config(state, chat_id).await;
        if cfg.get("antilink").and_then(|v| v.as_bool()).unwrap_or(false)
            && !is_group_admin(bot, chat_id, user.id, &state.config.creator_ids).await
        {
            let _ = bot.delete_message(chat_id, message.message_id).await;
            let _ = bot
                .send_html(
                    chat_id,
                    format!(
                        "🚫 <b>{}</b>, ссылки в этом чате запрещены!",
                        escape_html(&user.full_name())
                    ),
                )
                .await;
            return false;
        }
    }

    true
}

pub async fn cmd_welcome_set(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if !is_group_admin(bot, chat_id, user.id, &state.config.creator_ids).await {
        let _ = bot.send_html(chat_id, "❌ Только администраторы могут менять приветствие.").await;
        return;
    }
    let val = raw_args.trim();
    if val.is_empty() {
        let _ = bot
            .send_html(
                chat_id,
                "Использование: <code>!приветствие Добро пожаловать, {name}!</code>\n(Чтобы удалить, напишите <code>!приветствие удалить</code>)",
            )
            .await;
        return;
    }

    let is_delete = val.to_lowercase() == "удалить";
    let store_val = if is_delete {
        Value::Null
    } else {
        json!(val)
    };
    let _ = state
        .db
        .set_doc(
            &format!("chats/{chat_id}/settings/config"),
            json!({ "welcome_text": store_val }),
            true,
        )
        .await;
    state.cache.delete(&format!("chat_cfg:{chat_id}"));
    if is_delete {
        let _ = bot.send_html(chat_id, "✅ Приветствие удалено.").await;
    } else {
        let _ = bot.send_html(chat_id, "✅ Текст приветствия обновлён!").await;
    }
}

pub async fn cmd_add_rules(state: &AppState, bot: &BotClient, message: &Message, raw_rules: &str) {
    let Some(user) = &message.from else { return };
    if !state.config.creator_ids.contains(&user.id) {
        return;
    }
    let text = raw_rules.trim();
    if text.is_empty() {
        return;
    }
    let _ = state
        .db
        .set_doc("bot_settings/global_rules", json!({ "text": text }), true)
        .await;
    let _ = bot.send_html(message.chat.id, "✅ Правила чата успешно сохранены!").await;
}

pub async fn cmd_get_rules(state: &AppState, bot: &BotClient, message: &Message) {
    let rules = state
        .db
        .get_doc("bot_settings/global_rules")
        .await
        .ok()
        .flatten()
        .and_then(|d| d.get("text").and_then(|v| v.as_str()).map(str::to_string));

    match rules.filter(|s| !s.trim().is_empty()) {
        Some(r) => {
            let _ = bot
                .send_message(
                    SendMessageParams::new(message.chat.id, format!("📜 <b>Правила чата:</b>\n\n{r}"))
                        .parse_mode(Some("HTML")),
                )
                .await;
        }
        None => {
            let _ = bot.send_html(message.chat.id, "Правила чата еще не установлены.").await;
        }
    }
}

pub async fn cmd_note_set(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if !is_group_admin(bot, chat_id, user.id, &state.config.creator_ids).await {
        return;
    }
    let mut parts = raw_args.trim().splitn(2, char::is_whitespace);
    let note_name = parts.next().unwrap_or("").trim().to_lowercase();
    let note_text = parts.next().unwrap_or("").trim();
    let invalid_name = note_name.is_empty()
        || note_name.chars().count() > 32
        || note_name == "."
        || note_name == ".."
        || note_name.contains(['/', '\\', '?', '#', '%', '\0']);
    if invalid_name || note_text.is_empty() {
        let _ = bot
            .send_html(
                chat_id,
                "Использование: <code>!заметка [имя без /..] [текст]</code>\nВызов заметки: <code>?[имя]</code>",
            )
            .await;
        return;
    }
    let _ = state
        .db
        .set_doc(
            &format!("chats/{chat_id}/notes/{note_name}"),
            json!({ "text": note_text }),
            false,
        )
        .await;
    let _ = bot
        .send_html(
            chat_id,
            format!("📝 Заметка <code>?{}</code> сохранена!", escape_html(&note_name)),
        )
        .await;
}

pub async fn cmd_note_get(state: &AppState, bot: &BotClient, message: &Message, note_name: &str) {
    let clean = note_name.trim().trim_start_matches('?').to_lowercase();
    if clean.is_empty()
        || clean.chars().count() > 32
        || clean == "."
        || clean == ".."
        || clean.contains(['/', '\\', '?', '#', '%', '\0'])
    {
        return;
    }
    if let Ok(Some(doc)) = state
        .db
        .get_doc(&format!("chats/{}/notes/{clean}", message.chat.id))
        .await
    {
        if let Some(txt) = doc.get("text").and_then(|v| v.as_str()) {
            let _ = bot
                .send_message(
                    SendMessageParams::new(message.chat.id, txt.to_string()).parse_mode(None),
                )
                .await;
        }
    }
}

pub async fn cmd_toggle_antilink(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    enable: bool,
) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if !is_group_admin(bot, chat_id, user.id, &state.config.creator_ids).await {
        return;
    }
    let _ = state
        .db
        .set_doc(
            &format!("chats/{chat_id}/settings/config"),
            json!({ "antilink": enable }),
            true,
        )
        .await;
    state.cache.delete(&format!("chat_cfg:{chat_id}"));
    let msg = if enable {
        "🛡️ <b>Антилинк включён!</b> Удаление ссылок от участников."
    } else {
        "🔓 <b>Антилинк выключен.</b>"
    };
    let _ = bot.send_html(chat_id, msg).await;
}

pub async fn cmd_toggle_antivoice(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    enable: bool,
) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if !is_group_admin(bot, chat_id, user.id, &state.config.creator_ids).await {
        return;
    }
    let _ = state
        .db
        .set_doc(
            &format!("chats/{chat_id}/settings/config"),
            json!({ "antivoice": enable }),
            true,
        )
        .await;
    state.cache.delete(&format!("chat_cfg:{chat_id}"));
    let msg = if enable {
        "🔇 <b>Антивойс включён!</b> Удаление голосовых и кружочков."
    } else {
        "🔊 <b>Антивойс выключен.</b>"
    };
    let _ = bot.send_html(chat_id, msg).await;
}

pub async fn cmd_set_bio(state: &AppState, bot: &BotClient, message: &Message, raw_bio: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let bio_text = raw_bio.trim();
    if bio_text.is_empty() {
        let _ = bot
            .send_html(chat_id, "Напишите о себе: <code>/bio Я крутой перец</code>")
            .await;
        return;
    }
    if bio_text.chars().count() > 200 {
        let _ = bot
            .send_html(chat_id, "❌ Биография не должна превышать 200 символов.")
            .await;
        return;
    }
    let _ = state
        .user_mgr
        .update_user_field(chat_id, user.id, "bio", json!(bio_text))
        .await;
    let _ = bot.send_html(chat_id, "✅ Биография обновлена!").await;
}
