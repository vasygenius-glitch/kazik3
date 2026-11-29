use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Multipart, Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json};
use kazik_tg::{BotCommand, Chat, ChatMember, Dice, InlineKeyboardMarkup, User};
use rand::Rng;
use serde_json::{json, Value};

use crate::state::{now_unix, MediaEntry, PseudoTgState, StoredMessage};

fn ok_resp(result: Value) -> (StatusCode, Json<Value>) {
    (StatusCode::OK, Json(json!({ "ok": true, "result": result })))
}

fn err_resp(code: i64, desc: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::OK,
        Json(json!({ "ok": false, "error_code": code, "description": desc })),
    )
}

fn parse_form_field(name: &str, txt: String) -> Value {
    let keep_str = matches!(
        name,
        "text" | "caption" | "url" | "callback_query_id" | "emoji" | "parse_mode"
    );
    if !keep_str {
        serde_json::from_str::<Value>(&txt).unwrap_or_else(|_| Value::String(txt))
    } else {
        Value::String(txt)
    }
}

pub async fn handle_bot_method(
    State(state): State<Arc<PseudoTgState>>,
    Path((_token, method)): Path<(String, String)>,
    req: Request,
) -> impl IntoResponse {
    let ct = req
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();

    let params: Value = if ct.starts_with("multipart/form-data") {
        let mut mp = match Multipart::from_request(req, &state).await {
            Ok(mp) => mp,
            Err(e) => return err_resp(400, &format!("Invalid multipart: {e}")),
        };
        if matches!(
            method.as_str(),
            "sendPhoto" | "sendVoice" | "sendAudio" | "sendDocument" | "editMessageMedia"
        ) {
            return handle_multipart_method(state, &method, mp).await;
        }
        let mut map = serde_json::Map::new();
        while let Ok(Some(field)) = mp.next_field().await {
            let name = field.name().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            if let Ok(txt) = field.text().await {
                let val = parse_form_field(&name, txt);
                map.insert(name, val);
            }
        }
        Value::Object(map)
    } else if ct.starts_with("application/x-www-form-urlencoded") {
        let body_bytes = match axum::body::to_bytes(req.into_body(), 10 * 1024 * 1024).await {
            Ok(b) => b,
            Err(e) => return err_resp(400, &format!("Body read error: {e}")),
        };
        let mut map = serde_json::Map::new();
        for (k, v) in url::form_urlencoded::parse(&body_bytes) {
            let val = parse_form_field(&k, v.into_owned());
            map.insert(k.into_owned(), val);
        }
        Value::Object(map)
    } else {
        let body_bytes = match axum::body::to_bytes(req.into_body(), 10 * 1024 * 1024).await {
            Ok(b) => b,
            Err(e) => return err_resp(400, &format!("Body read error: {e}")),
        };
        if body_bytes.is_empty() {
            json!({})
        } else {
            serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}))
        }
    };

    match method.as_str() {
        "getMe" => ok_resp(serde_json::to_value(&state.bot_user).unwrap()),
        "deleteWebhook" | "setChatMenuButton" => ok_resp(json!(true)),
        "setMyCommands" => {
            if let Ok(cmds) =
                serde_json::from_value::<Vec<BotCommand>>(params["commands"].clone())
            {
                let mut inner = state.inner.lock().await;
                inner.commands = cmds.clone();
                drop(inner);
                state.emit(json!({ "type": "commands_updated", "commands": cmds }));
            }
            ok_resp(json!(true))
        }
        "getUpdates" => handle_get_updates(state, params).await,
        "sendMessage" => handle_send_message(state, params).await,
        "sendDice" => handle_send_dice(state, params).await,
        "editMessageText" | "editMessageCaption" => handle_edit_message_text(state, params).await,
        "editMessageReplyMarkup" => handle_edit_markup(state, params).await,
        "deleteMessage" => handle_delete_message(state, params).await,
        "answerCallbackQuery" => {
            let text = params
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let show_alert = params
                .get("show_alert")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !text.is_empty() {
                state.emit(json!({
                    "type": "callback_alert",
                    "text": text,
                    "show_alert": show_alert
                }));
            }
            ok_resp(json!(true))
        }
        "getChat" => {
            let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let inner = state.inner.lock().await;
            let chat = inner
                .chats
                .iter()
                .find(|c| c.id == chat_id)
                .cloned()
                .unwrap_or_else(|| Chat {
                    id: chat_id,
                    chat_type: if chat_id < 0 { "supergroup" } else { "private" }.into(),
                    title: if chat_id < 0 { Some("Тест-Группа".into()) } else { None },
                    username: None,
                    first_name: None,
                    last_name: None,
                    permissions: None,
                });
            ok_resp(serde_json::to_value(chat).unwrap())
        }
        "getChatMember" => {
            let user_id = params.get("user_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let inner = state.inner.lock().await;
            let member = inner
                .users
                .iter()
                .find(|u| u.id == user_id)
                .map(|u| ChatMember {
                    status: u.role.clone(),
                    user: u.to_tg_user(),
                    is_member: Some(true),
                })
                .unwrap_or_else(|| ChatMember {
                    status: "member".to_string(),
                    user: User {
                        id: user_id,
                        is_bot: false,
                        first_name: format!("Игрок {user_id}"),
                        last_name: None,
                        username: None,
                        has_main_web_app: None,
                    },
                    is_member: Some(true),
                });
            ok_resp(serde_json::to_value(member).unwrap())
        }
        "getChatAdministrators" => {
            let inner = state.inner.lock().await;
            let admins: Vec<ChatMember> = inner
                .users
                .iter()
                .filter(|u| matches!(u.role.as_str(), "creator" | "administrator"))
                .map(|u| ChatMember {
                    status: u.role.clone(),
                    user: u.to_tg_user(),
                    is_member: Some(true),
                })
                .collect();
            ok_resp(serde_json::to_value(admins).unwrap())
        }
        "restrictChatMember" => {
            let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let user_id = params.get("user_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let until = params.get("until_date").and_then(|v| v.as_i64()).unwrap_or(0);
            let mut inner = state.inner.lock().await;
            inner.mutes.insert((chat_id, user_id), until);
            drop(inner);
            state.emit(json!({
                "type": "mute",
                "chat_id": chat_id,
                "user_id": user_id,
                "until_date": until
            }));
            ok_resp(json!(true))
        }
        "banChatMember" => {
            let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let user_id = params.get("user_id").and_then(|v| v.as_i64()).unwrap_or(0);
            state.emit(json!({
                "type": "ban",
                "chat_id": chat_id,
                "user_id": user_id
            }));
            ok_resp(json!(true))
        }
        "unbanChatMember" => {
            let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let user_id = params.get("user_id").and_then(|v| v.as_i64()).unwrap_or(0);
            state.emit(json!({
                "type": "unban",
                "chat_id": chat_id,
                "user_id": user_id
            }));
            ok_resp(json!(true))
        }
        "exportChatInviteLink" => {
            let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
            ok_resp(json!(format!("https://t.me/+pseudo_invite_{}", chat_id.abs())))
        }
        "forwardMessage" | "copyMessage" => {
            let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let from_chat_id = params.get("from_chat_id").and_then(|v| v.as_i64()).unwrap_or(chat_id);
            let from_msg_id = params.get("message_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let mut inner = state.inner.lock().await;
            let copied_text = inner
                .messages
                .get(&from_chat_id)
                .and_then(|list| list.iter().find(|m| m.message_id == from_msg_id))
                .map(|m| m.text.clone())
                .unwrap_or_else(|| "[пересланное сообщение]".to_string());
            let new_id = state.next_msg_id.fetch_add(1, Ordering::SeqCst);
            let sm = StoredMessage {
                message_id: new_id,
                chat_id,
                date: now_unix(),
                from: state.bot_user.clone(),
                text: copied_text,
                reply_to_message_id: None,
                reply_to_preview: None,
                reply_markup: None,
                media_url: None,
                media_type: None,
                dice: None,
                edited: false,
            };
            inner.messages.entry(chat_id).or_default().push(sm.clone());
            let tg_msg = state.stored_to_tg_message(&inner, &sm);
            drop(inner);
            state.emit(json!({ "type": "message_new", "message": sm }));
            if method == "forwardMessage" {
                ok_resp(serde_json::to_value(tg_msg).unwrap())
            } else {
                ok_resp(json!({ "message_id": new_id }))
            }
        }
        other => err_resp(404, &format!("Unsupported Bot API method in pseudo-tg: {other}")),
    }
}

use axum::extract::FromRequest;

async fn handle_get_updates(
    state: Arc<PseudoTgState>,
    params: Value,
) -> (StatusCode, Json<Value>) {
    let offset = params.get("offset").and_then(|v| v.as_i64()).unwrap_or(0);
    let timeout = params
        .get("timeout")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(25);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
    loop {
        let notified = state.update_notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        {
            let mut inner = state.inner.lock().await;
            while let Some(front) = inner.updates.front() {
                if front.update_id < offset {
                    inner.updates.pop_front();
                } else {
                    break;
                }
            }
            if !inner.updates.is_empty() {
                let batch: Vec<_> = inner.updates.iter().cloned().collect();
                return ok_resp(serde_json::to_value(batch).unwrap());
            }
        }
        if timeout == 0 || tokio::time::Instant::now() >= deadline {
            return ok_resp(json!([]));
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let _ = tokio::time::timeout(remaining, notified).await;
    }
}

async fn handle_send_message(
    state: Arc<PseudoTgState>,
    params: Value,
) -> (StatusCode, Json<Value>) {
    let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let text = params
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let reply_to = params.get("reply_to_message_id").and_then(|v| v.as_i64());
    let reply_markup: Option<InlineKeyboardMarkup> = params
        .get("reply_markup")
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    let msg_id = state.next_msg_id.fetch_add(1, Ordering::SeqCst);
    let mut inner = state.inner.lock().await;
    let reply_preview = reply_to.and_then(|rid| {
        inner
            .messages
            .get(&chat_id)
            .and_then(|list| list.iter().find(|m| m.message_id == rid))
            .map(|m| {
                let snippet: String = m.text.chars().take(60).collect();
                format!("{}: {}", m.from.first_name, snippet)
            })
    });
    let sm = StoredMessage {
        message_id: msg_id,
        chat_id,
        date: now_unix(),
        from: state.bot_user.clone(),
        text,
        reply_to_message_id: reply_to,
        reply_to_preview: reply_preview,
        reply_markup,
        media_url: None,
        media_type: None,
        dice: None,
        edited: false,
    };
    inner.messages.entry(chat_id).or_default().push(sm.clone());
    let tg_msg = state.stored_to_tg_message(&inner, &sm);
    drop(inner);

    state.emit(json!({ "type": "message_new", "message": sm }));
    ok_resp(serde_json::to_value(tg_msg).unwrap())
}

async fn handle_edit_message_text(
    state: Arc<PseudoTgState>,
    params: Value,
) -> (StatusCode, Json<Value>) {
    let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let message_id = params.get("message_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let text = params
        .get("text")
        .or_else(|| params.get("caption"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let has_markup_field = params.get("reply_markup").is_some();
    let reply_markup: Option<InlineKeyboardMarkup> = params
        .get("reply_markup")
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    let mut inner = state.inner.lock().await;
    let found = inner
        .messages
        .get_mut(&chat_id)
        .and_then(|list| list.iter_mut().find(|m| m.message_id == message_id));
    let Some(m) = found else {
        return err_resp(400, "Bad Request: message to edit not found");
    };
    m.text = text;
    if has_markup_field {
        m.reply_markup = reply_markup;
    } else {
        m.reply_markup = None;
    }
    m.edited = true;
    let updated = m.clone();
    let tg_msg = state.stored_to_tg_message(&inner, &updated);
    drop(inner);

    state.emit(json!({ "type": "message_edit", "message": updated }));
    ok_resp(serde_json::to_value(tg_msg).unwrap())
}

async fn handle_edit_markup(
    state: Arc<PseudoTgState>,
    params: Value,
) -> (StatusCode, Json<Value>) {
    let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let message_id = params.get("message_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let reply_markup: Option<InlineKeyboardMarkup> = params
        .get("reply_markup")
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    let mut inner = state.inner.lock().await;
    let found = inner
        .messages
        .get_mut(&chat_id)
        .and_then(|list| list.iter_mut().find(|m| m.message_id == message_id));
    let Some(m) = found else {
        return err_resp(400, "Bad Request: message to edit not found");
    };
    m.reply_markup = reply_markup;
    m.edited = true;
    let updated = m.clone();
    let tg_msg = state.stored_to_tg_message(&inner, &updated);
    drop(inner);

    state.emit(json!({ "type": "message_edit", "message": updated }));
    ok_resp(serde_json::to_value(tg_msg).unwrap())
}

async fn handle_delete_message(
    state: Arc<PseudoTgState>,
    params: Value,
) -> (StatusCode, Json<Value>) {
    let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let message_id = params.get("message_id").and_then(|v| v.as_i64()).unwrap_or(0);

    let mut inner = state.inner.lock().await;
    if let Some(list) = inner.messages.get_mut(&chat_id) {
        list.retain(|m| m.message_id != message_id);
    }
    drop(inner);

    state.emit(json!({
        "type": "message_delete",
        "chat_id": chat_id,
        "message_id": message_id
    }));
    ok_resp(json!(true))
}

async fn handle_send_dice(
    state: Arc<PseudoTgState>,
    params: Value,
) -> (StatusCode, Json<Value>) {
    let chat_id = params.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let emoji = params
        .get("emoji")
        .and_then(|v| v.as_str())
        .unwrap_or("🎲")
        .to_string();
    let val = {
        let mut rng = rand::thread_rng();
        match emoji.as_str() {
            "🏀" | "⚽" => rng.gen_range(1..=5),
            "🎰" => rng.gen_range(1..=64),
            _ => rng.gen_range(1..=6),
        }
    };
    let text = format!("{emoji} (выпало: {val})");
    let msg_id = state.next_msg_id.fetch_add(1, Ordering::SeqCst);
    let mut inner = state.inner.lock().await;
    let sm = StoredMessage {
        message_id: msg_id,
        chat_id,
        date: now_unix(),
        from: state.bot_user.clone(),
        text,
        reply_to_message_id: None,
        reply_to_preview: None,
        reply_markup: None,
        media_url: None,
        media_type: None,
        dice: Some(Dice { emoji, value: val }),
        edited: false,
    };
    inner.messages.entry(chat_id).or_default().push(sm.clone());
    let tg_msg = state.stored_to_tg_message(&inner, &sm);
    drop(inner);

    state.emit(json!({ "type": "message_new", "message": sm }));
    ok_resp(serde_json::to_value(tg_msg).unwrap())
}

async fn handle_multipart_method(
    state: Arc<PseudoTgState>,
    method: &str,
    mut mp: Multipart,
) -> (StatusCode, Json<Value>) {
    let mut chat_id: i64 = 0;
    let mut message_id: Option<i64> = None;
    let mut caption = String::new();
    let mut reply_markup: Option<InlineKeyboardMarkup> = None;
    let mut media_bytes: Option<Vec<u8>> = None;
    let mut media_ct = "application/octet-stream".to_string();

    while let Ok(Some(field)) = mp.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "chat_id" => {
                if let Ok(t) = field.text().await {
                    chat_id = t.parse().unwrap_or(0);
                }
            }
            "message_id" => {
                if let Ok(t) = field.text().await {
                    message_id = t.parse().ok();
                }
            }
            "media" => {
                if let Ok(t) = field.text().await {
                    if let Ok(v) = serde_json::from_str::<Value>(&t) {
                        if let Some(cap) = v.get("caption").and_then(|c| c.as_str()) {
                            caption = cap.to_string();
                        }
                    }
                }
            }
            "caption" => {
                if let Ok(t) = field.text().await {
                    caption = t;
                }
            }
            "reply_markup" => {
                if let Ok(t) = field.text().await {
                    reply_markup = serde_json::from_str(&t).ok();
                }
            }
            "photo" | "photo_file" | "voice" | "audio" | "document" => {
                if let Some(ct) = field.content_type() {
                    media_ct = ct.to_string();
                } else {
                    media_ct = match name.as_str() {
                        "photo" | "photo_file" => "image/png".to_string(),
                        "voice" | "audio" => "audio/mpeg".to_string(),
                        _ => "application/octet-stream".to_string(),
                    };
                }
                if let Ok(b) = field.bytes().await {
                    media_bytes = Some(b.to_vec());
                }
            }
            _ => {}
        }
    }

    let media_type = match method {
        "sendPhoto" | "editMessageMedia" => "photo",
        "sendVoice" => "voice",
        "sendAudio" => "audio",
        _ => "document",
    };

    let media_id = uuid::Uuid::new_v4().simple().to_string();
    let media_url = if media_bytes.is_some() {
        Some(format!("/media/{media_id}"))
    } else {
        None
    };

    let mut inner = state.inner.lock().await;
    if let Some(bytes) = media_bytes {
        inner.media.insert(
            media_id,
            MediaEntry {
                content_type: media_ct,
                bytes,
            },
        );
    }

    if method == "editMessageMedia" {
        let mid = message_id.unwrap_or(0);
        let found = inner
            .messages
            .get_mut(&chat_id)
            .and_then(|list| list.iter_mut().find(|m| m.message_id == mid));
        let Some(m) = found else {
            return err_resp(400, "Bad Request: message to edit not found");
        };
        m.text = caption;
        if media_url.is_some() {
            m.media_url = media_url;
        }
        m.media_type = Some(media_type.to_string());
        m.reply_markup = reply_markup;
        m.edited = true;
        let updated = m.clone();
        let tg_msg = state.stored_to_tg_message(&inner, &updated);
        drop(inner);

        state.emit(json!({ "type": "message_edit", "message": updated }));
        return ok_resp(serde_json::to_value(tg_msg).unwrap());
    }

    let msg_id = state.next_msg_id.fetch_add(1, Ordering::SeqCst);
    let sm = StoredMessage {
        message_id: msg_id,
        chat_id,
        date: now_unix(),
        from: state.bot_user.clone(),
        text: caption,
        reply_to_message_id: None,
        reply_to_preview: None,
        reply_markup,
        media_url,
        media_type: Some(media_type.to_string()),
        dice: None,
        edited: false,
    };
    inner.messages.entry(chat_id).or_default().push(sm.clone());
    let tg_msg = state.stored_to_tg_message(&inner, &sm);
    drop(inner);

    state.emit(json!({ "type": "message_new", "message": sm }));
    ok_resp(serde_json::to_value(tg_msg).unwrap())
}
