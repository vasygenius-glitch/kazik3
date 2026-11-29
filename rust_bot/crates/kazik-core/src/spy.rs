use std::collections::BTreeSet;
use std::time::Instant;

use kazik_tg::{BotClient, Message, SendMessageParams};
use serde_json::{json, Value};
use tracing::warn;

use crate::escape::escape_html;
use crate::state::AppState;

const SPY_CACHE_TTL_SECS: f64 = 300.0;

#[derive(Default, Clone)]
pub struct SpyCacheState {
    pub chats: Option<BTreeSet<i64>>,
    pub spy_all: bool,
    pub loaded_at: Option<Instant>,
}

impl SpyCacheState {
    fn is_valid(&self) -> bool {
        self.chats.is_some()
            && self
                .loaded_at
                .is_some_and(|t| t.elapsed().as_secs_f64() < SPY_CACHE_TTL_SECS)
    }
}

fn parse_chats(raw: Option<&Value>) -> BTreeSet<i64> {
    let mut set = BTreeSet::new();
    if let Some(arr) = raw.and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(cid) = item.as_i64().or_else(|| item.as_str().and_then(|s| s.parse().ok())) {
                set.insert(cid);
            }
        }
    }
    set
}

async fn ensure_loaded(state: &AppState) -> (BTreeSet<i64>, bool) {
    let mut guard = state.spy_state.lock().await;
    if !guard.is_valid() {
        match state.db.get_doc("bot_settings/spy_chats").await {
            Ok(opt) => {
                let data = opt.unwrap_or_else(|| json!({}));
                guard.chats = Some(parse_chats(data.get("chats")));
                guard.spy_all = data
                    .get("spy_all")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                guard.loaded_at = Some(Instant::now());
            }
            Err(e) => {
                warn!("spy_chats DB error (keeping previous cache): {e}");
                guard.loaded_at = Some(Instant::now());
            }
        }
    }
    (guard.chats.clone().unwrap_or_default(), guard.spy_all)
}

pub async fn invalidate_cache(state: &AppState) {
    let mut guard = state.spy_state.lock().await;
    guard.chats = None;
    guard.loaded_at = None;
}

pub async fn get_spy_chats(state: &AppState) -> Vec<i64> {
    let (chats, _) = ensure_loaded(state).await;
    chats.into_iter().collect()
}

pub async fn is_spy_all_enabled(state: &AppState) -> bool {
    let (_, all) = ensure_loaded(state).await;
    all
}

pub async fn is_spy_enabled(state: &AppState, chat_id: i64) -> bool {
    let (chats, all) = ensure_loaded(state).await;
    all || chats.contains(&chat_id)
}

pub async fn toggle_spy(state: &AppState, chat_id: i64) -> bool {
    let mut guard = state.spy_state.lock().await;
    let data = state
        .db
        .get_doc("bot_settings/spy_chats")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let mut chats = parse_chats(data.get("chats"));
    let spy_all = data.get("spy_all").and_then(|v| v.as_bool()).unwrap_or(false);
    let enabled = if chats.contains(&chat_id) {
        chats.remove(&chat_id);
        false
    } else {
        chats.insert(chat_id);
        true
    };
    let arr: Vec<Value> = chats.iter().map(|c| json!(c)).collect();
    let _ = state
        .db
        .set_doc("bot_settings/spy_chats", json!({ "chats": arr }), true)
        .await;
    guard.chats = Some(chats);
    guard.spy_all = spy_all;
    guard.loaded_at = Some(Instant::now());
    enabled
}

pub async fn disable_spy(state: &AppState, chat_id: i64) -> bool {
    let mut guard = state.spy_state.lock().await;
    let data = state
        .db
        .get_doc("bot_settings/spy_chats")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let mut chats = parse_chats(data.get("chats"));
    let spy_all = data.get("spy_all").and_then(|v| v.as_bool()).unwrap_or(false);
    chats.remove(&chat_id);
    let arr: Vec<Value> = chats.iter().map(|c| json!(c)).collect();
    let _ = state
        .db
        .set_doc("bot_settings/spy_chats", json!({ "chats": arr }), true)
        .await;
    guard.chats = Some(chats);
    guard.spy_all = spy_all;
    guard.loaded_at = Some(Instant::now());
    false
}

pub async fn toggle_spy_all(state: &AppState) -> bool {
    let mut guard = state.spy_state.lock().await;
    let data = state
        .db
        .get_doc("bot_settings/spy_chats")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let chats = parse_chats(data.get("chats"));
    let new_state = !data.get("spy_all").and_then(|v| v.as_bool()).unwrap_or(false);
    let _ = state
        .db
        .set_doc("bot_settings/spy_chats", json!({ "spy_all": new_state }), true)
        .await;
    guard.chats = Some(chats);
    guard.spy_all = new_state;
    guard.loaded_at = Some(Instant::now());
    new_state
}

pub async fn disable_spy_all(state: &AppState) -> bool {
    let mut guard = state.spy_state.lock().await;
    let data = state
        .db
        .get_doc("bot_settings/spy_chats")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    let chats = parse_chats(data.get("chats"));
    let _ = state
        .db
        .set_doc("bot_settings/spy_chats", json!({ "spy_all": false }), true)
        .await;
    guard.chats = Some(chats);
    guard.spy_all = false;
    guard.loaded_at = Some(Instant::now());
    false
}

pub async fn forward_spy_message(state: &AppState, bot: &BotClient, message: &Message) {
    let chat_id = message.chat.id;
    if !is_spy_enabled(state, chat_id).await {
        return;
    }

    let destinations: BTreeSet<i64> = state
        .config
        .creator_ids
        .iter()
        .copied()
        .filter(|&id| id != 0)
        .collect();
    if destinations.is_empty() {
        return;
    }

    let (from_user_name, from_user_id, username_str) = if let Some(u) = &message.from {
        let un = u
            .username
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| format!("@{} | ", escape_html(s)))
            .unwrap_or_default();
        (escape_html(&u.full_name()), u.id, un)
    } else if let Some(sc) = &message.sender_chat {
        let un = sc
            .username
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| format!("@{} | ", escape_html(s)))
            .unwrap_or_default();
        (
            escape_html(sc.title.as_deref().unwrap_or("Unknown Chat")),
            sc.id,
            un,
        )
    } else {
        ("Unknown".to_string(), 0, String::new())
    };

    let safe_chat_title = escape_html(message.chat.title.as_deref().unwrap_or("Чат"));
    let forward_info = if message.forward_origin.is_some() {
        " [Переслано]"
    } else {
        ""
    };
    let reply_info = if let Some(rep) = &message.reply_to_message {
        let rep_text = rep.content_text();
        if !rep_text.is_empty() {
            let mut snippet: String = rep_text.chars().take(60).collect();
            if rep_text.chars().count() > 60 {
                snippet.push_str("...");
            }
            format!(
                " [Ответ на MSG: {} (<i>«{}»</i>)]",
                rep.message_id,
                escape_html(&snippet)
            )
        } else {
            format!(" [Ответ на MSG: {}]", rep.message_id)
        }
    } else {
        String::new()
    };

    let mut content_parts = Vec::new();
    if let Some(t) = &message.text {
        if !t.is_empty() {
            let mut s: String = t.chars().take(3000).collect();
            if t.chars().count() > 3000 {
                s.push_str("... (обрезано)");
            }
            content_parts.push(format!("\n💬 <b>Текст:</b>\n{}", escape_html(&s)));
        }
    }
    if let Some(c) = &message.caption {
        if !c.is_empty() {
            let mut s: String = c.chars().take(3000).collect();
            if c.chars().count() > 3000 {
                s.push_str("... (обрезано)");
            }
            content_parts.push(format!("\n📝 <b>Подпись:</b>\n{}", escape_html(&s)));
        }
    }

    let mut has_media = false;
    if message.photo.as_ref().and_then(|v| v.as_array()).is_some_and(|p| !p.is_empty()) {
        has_media = true;
        content_parts.push("📷 <b>[Фото]</b>".to_string());
    } else if let Some(v) = &message.video {
        has_media = true;
        let dur = v.get("duration").and_then(|x| x.as_i64()).map(|d| format!(" ({d} сек)")).unwrap_or_default();
        content_parts.push(format!("🎬 <b>[Видео{dur}]</b>"));
    } else if let Some(vn) = &message.video_note {
        has_media = true;
        let dur = vn.get("duration").and_then(|x| x.as_i64()).map(|d| format!(" ({d} сек)")).unwrap_or_default();
        content_parts.push(format!("⭕ <b>[Видеосообщение / Кружочек{dur}]</b>"));
    } else if let Some(vc) = &message.voice {
        has_media = true;
        let dur = vc.get("duration").and_then(|x| x.as_i64()).map(|d| format!(" ({d} сек)")).unwrap_or_default();
        content_parts.push(format!("🎤 <b>[Голосовое сообщение{dur}]</b>"));
    } else if let Some(au) = &message.audio {
        has_media = true;
        let title = au.get("title").or_else(|| au.get("file_name")).and_then(|x| x.as_str()).unwrap_or("");
        let dur = au.get("duration").and_then(|x| x.as_i64()).map(|d| format!(" ({d} сек)")).unwrap_or_default();
        content_parts.push(format!("🎵 <b>[Аудио: {}{dur}]</b>", escape_html(title)));
    } else if let Some(doc) = &message.document {
        has_media = true;
        let fname = doc.get("file_name").and_then(|x| x.as_str()).unwrap_or("документ");
        content_parts.push(format!("📄 <b>[Документ: {}]</b>", escape_html(fname)));
    } else if let Some(st) = &message.sticker {
        has_media = true;
        let emoji = st.get("emoji").and_then(|x| x.as_str()).unwrap_or("");
        content_parts.push(format!("🖼 <b>[Стикер {emoji}]</b>"));
    } else if message.animation.is_some() {
        has_media = true;
        content_parts.push("🎞 <b>[GIF / Анимация]</b>".to_string());
    } else if let Some(d) = &message.dice {
        content_parts.push(format!("🎲 <b>[Дайс: {} | Значение: {}]</b>", d.emoji, d.value));
    } else if let Some(p) = &message.poll {
        let q = p.get("question").and_then(|x| x.as_str()).unwrap_or("");
        content_parts.push(format!("📊 <b>[Опрос: {}]</b>", escape_html(q)));
    } else if let Some(loc) = &message.location {
        let lat = loc.get("latitude").and_then(|x| x.as_f64()).unwrap_or(0.0);
        let lon = loc.get("longitude").and_then(|x| x.as_f64()).unwrap_or(0.0);
        content_parts.push(format!("📍 <b>[Геолокация: {lat}, {lon}]</b>"));
    } else if let Some(ct) = &message.contact {
        let fn_ = ct.get("first_name").and_then(|x| x.as_str()).unwrap_or("");
        let ln_ = ct.get("last_name").and_then(|x| x.as_str()).unwrap_or("");
        let ph = ct.get("phone_number").and_then(|x| x.as_str()).unwrap_or("");
        let cname = format!("{fn_} {ln_}").trim().to_string();
        content_parts.push(format!("📞 <b>[Контакт: {} ({})]</b>", escape_html(&cname), escape_html(ph)));
    }

    let content_str = if content_parts.is_empty() {
        "\n<i>(Пустое сообщение или системное действие)</i>".to_string()
    } else {
        content_parts.join("\n")
    };

    let clean_cid = chat_id.to_string().trim_start_matches("-100").trim_start_matches('-').to_string();
    let msg_id = message.message_id;
    let msg_id_display = if !clean_cid.is_empty() {
        format!("<a href=\"https://t.me/c/{clean_cid}/{msg_id}\">{msg_id}</a>")
    } else {
        format!("<code>{msg_id}</code>")
    };

    let spy_text = format!(
        "👁 <b>[{safe_chat_title} | <code>{chat_id}</code>]</b>\n\
         👤 <b>{from_user_name}</b> ({username_str}ID: <code>{from_user_id}</code>)\n\
         🆔 MSG: {msg_id_display}{forward_info}{reply_info}\n\
         {content_str}"
    );

    for dest in destinations {
        if let Err(e) = bot
            .send_message(SendMessageParams::new(dest, spy_text.clone()))
            .await
        {
            warn!("Spy send failed to {dest}: {e}");
        }
        if has_media {
            if bot.forward_message(dest, chat_id, msg_id).await.is_err() {
                let _ = bot.copy_message(dest, chat_id, msg_id).await;
            }
        }
    }
}
