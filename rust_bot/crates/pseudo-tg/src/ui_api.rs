use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Json};
use futures::stream::Stream;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

use crate::state::{now_unix, PseudoTgState, SimulatedUser};

type HmacSha256 = Hmac<Sha256>;

pub async fn serve_ui() -> impl IntoResponse {
    Html(include_str!("ui.html"))
}

pub async fn serve_media(
    State(state): State<Arc<PseudoTgState>>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let inner = state.inner.lock().await;
    if let Some(entry) = inner.media.get(&id) {
        (
            StatusCode::OK,
            [(header::CONTENT_TYPE, entry.content_type.clone())],
            entry.bytes.clone(),
        )
            .into_response()
    } else {
        (StatusCode::NOT_FOUND, "Not found").into_response()
    }
}

pub async fn get_state(State(state): State<Arc<PseudoTgState>>) -> impl IntoResponse {
    let inner = state.inner.lock().await;
    let mutes: Vec<Value> = inner
        .mutes
        .iter()
        .map(|((cid, uid), until)| json!({ "chat_id": cid, "user_id": uid, "until_date": until }))
        .collect();
    Json(json!({
        "bot": state.bot_user,
        "chats": inner.chats,
        "users": inner.users,
        "messages": inner.messages,
        "commands": inner.commands,
        "mutes": mutes
    }))
}

pub async fn sse_events(
    State(state): State<Arc<PseudoTgState>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.events_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|res| match res {
        Ok(val) => Some(Ok(Event::default().data(val.to_string()))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    )
}

#[derive(Deserialize)]
pub struct SendReq {
    pub chat_id: i64,
    pub user_id: i64,
    pub text: String,
    #[serde(default)]
    pub reply_to_message_id: Option<i64>,
}

pub async fn ui_send_message(
    State(state): State<Arc<PseudoTgState>>,
    Json(req): Json<SendReq>,
) -> impl IntoResponse {
    let msg = state
        .push_user_message(req.chat_id, req.user_id, req.text, req.reply_to_message_id)
        .await;
    Json(json!({ "ok": true, "message": msg }))
}

#[derive(Deserialize)]
pub struct CallbackReq {
    pub chat_id: i64,
    pub user_id: i64,
    pub message_id: i64,
    pub data: String,
}

pub async fn ui_send_callback(
    State(state): State<Arc<PseudoTgState>>,
    Json(req): Json<CallbackReq>,
) -> impl IntoResponse {
    state
        .push_callback(req.chat_id, req.user_id, req.message_id, req.data)
        .await;
    Json(json!({ "ok": true }))
}

#[derive(Deserialize)]
pub struct AddUserReq {
    pub id: i64,
    pub first_name: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

pub async fn ui_add_user(
    State(state): State<Arc<PseudoTgState>>,
    Json(req): Json<AddUserReq>,
) -> impl IntoResponse {
    let mut inner = state.inner.lock().await;
    if inner.users.iter().any(|u| u.id == req.id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "User ID already exists" })),
        );
    }
    let user = SimulatedUser {
        id: req.id,
        first_name: req.first_name,
        last_name: None,
        username: req.username.filter(|s| !s.trim().is_empty()),
        is_bot: false,
        role: req.role.unwrap_or_else(|| "member".to_string()),
    };
    inner.users.push(user.clone());
    drop(inner);
    state.emit(json!({ "type": "user_added", "user": user }));
    (StatusCode::OK, Json(json!({ "ok": true, "user": user })))
}

#[derive(Deserialize)]
pub struct ClearReq {
    pub chat_id: i64,
}

pub async fn ui_clear_chat(
    State(state): State<Arc<PseudoTgState>>,
    Json(req): Json<ClearReq>,
) -> impl IntoResponse {
    let mut inner = state.inner.lock().await;
    inner.messages.remove(&req.chat_id);
    drop(inner);
    state.emit(json!({ "type": "chat_cleared", "chat_id": req.chat_id }));
    Json(json!({ "ok": true }))
}

#[derive(Deserialize)]
pub struct SignInitDataReq {
    pub user_id: i64,
    #[serde(default)]
    pub start_param: String,
}

pub async fn ui_sign_init_data(
    State(state): State<Arc<PseudoTgState>>,
    Json(req): Json<SignInitDataReq>,
) -> impl IntoResponse {
    let inner = state.inner.lock().await;
    let user = inner
        .users
        .iter()
        .find(|u| u.id == req.user_id)
        .cloned()
        .unwrap_or(SimulatedUser {
            id: req.user_id,
            first_name: format!("Игрок {}", req.user_id),
            last_name: None,
            username: None,
            is_bot: false,
            role: "member".to_string(),
        });
    drop(inner);

    let user_json = serde_json::to_string(&json!({
        "id": user.id,
        "first_name": user.first_name,
        "username": user.username.unwrap_or_default()
    }))
    .unwrap();
    let now_str = now_unix().to_string();

    let mut pairs = vec![
        ("auth_date", now_str.clone()),
        ("user", user_json.clone()),
    ];
    if !req.start_param.is_empty() {
        pairs.push(("start_param", req.start_param.clone()));
    }
    pairs.sort_by(|a, b| a.0.cmp(b.0));

    let dcs = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n");

    let mut sec = HmacSha256::new_from_slice(b"WebAppData").unwrap();
    sec.update(state.bot_token.as_bytes());
    let mut calc = HmacSha256::new_from_slice(&sec.finalize().into_bytes()).unwrap();
    calc.update(dcs.as_bytes());
    let hash = hex::encode(calc.finalize().into_bytes());

    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    ser.append_pair("auth_date", &now_str);
    ser.append_pair("user", &user_json);
    if !req.start_param.is_empty() {
        ser.append_pair("start_param", &req.start_param);
    }
    ser.append_pair("hash", &hash);

    Json(json!({ "ok": true, "init_data": ser.finish() }))
}
