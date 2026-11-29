use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::State;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Json, Redirect};
use axum::routing::{get, post};
use axum::Router;
use serde_json::{json, Value};
use tower_http::services::ServeDir;

use crate::state::AppState;
use crate::v2::security::{parse_chat_token, verify_init_data};

const CSP: &str = "default-src 'self'; script-src 'self' https://telegram.org; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; connect-src 'self'; font-src 'self'; media-src 'self' data: blob:; object-src 'none'; base-uri 'none'";

async fn app_redirect() -> impl IntoResponse {
    Redirect::permanent("/app/")
}

async fn app_index(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let index_path = PathBuf::from(&state.config.web_dir).join("index.html");
    match tokio::fs::read_to_string(&index_path).await {
        Ok(mut html) => {
            let ver = env!("CARGO_PKG_VERSION");
            html = html.replace("__VER__", ver);
            let mut resp = Html(html).into_response();
            resp.headers_mut().insert(
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(CSP),
            );
            resp.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-store"),
            );
            resp
        }
        Err(_) => (
            StatusCode::NOT_FOUND,
            "v2/web/index.html not found",
        )
            .into_response(),
    }
}

async fn api_boot_stub(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    let init_data = headers
        .get("X-Telegram-Init-Data")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let verified = verify_init_data(&state.config.bot_token, init_data, None);
    let Some(v) = verified else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "auth", "text": "Открой приложение из Telegram." })),
        );
    };
    let uid = v.user.get("id").and_then(|x| x.as_i64()).unwrap_or(0);
    if !state.v2_limiter.allow(&format!("boot:{uid}")) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "ok": false, "error": "rate_limit", "text": "Слишком много запросов. Подожди немного." })),
        );
    }
    let raw_c = body
        .get("c")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&v.start_param);
    let chat_id = if !raw_c.trim().is_empty() {
        let Some(parsed) = parse_chat_token(&state.config.bot_token, raw_c) else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "bad_chat_token", "text": "Неверная ссылка чата." })),
            );
        };
        parsed
    } else {
        state.user_mgr.load_user_primary_chat(uid).await;
        let resolved = state.user_mgr.resolve_chat_id(uid, uid);
        if resolved >= 0 {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "no_chat", "text": "Открой /v2 из своего группового чата." })),
            );
        }
        resolved
    };
    if !state.config.creator_ids.contains(&uid) && state.get_banned_chats(false).await.contains(&chat_id) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "chat_banned", "text": "Этот чат заблокирован." })),
        );
    }
    if !state.v2_settings.enabled(&state.db, chat_id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "v2_disabled", "text": "Казик V2 отключён в этом чате." })),
        );
    }
    let u_data = state
        .user_mgr
        .get_user_data(chat_id, uid, None, None)
        .await
        .unwrap_or_else(|_| json!({}));
    if u_data.get("is_banned").and_then(|x| x.as_bool()).unwrap_or(false) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "banned", "text": "Ваш аккаунт заблокирован." })),
        );
    }
    let balance = u_data.get("balance").and_then(|x| x.as_i64()).unwrap_or(0);
    let name = v
        .user
        .get("first_name")
        .and_then(|x| x.as_str())
        .unwrap_or("Игрок");
    let handle = state.v2_handles.handle_for(&state.config.bot_token, uid);

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "stage": 1,
            "note": "Казик V2 Stage 1 (базовая авторизация и баланс; игровые эндпоинты V2 будут перенесены на Этапе 2).",
            "chat_id": chat_id,
            "user": { "name": name, "handle": handle, "balance": balance }
        })),
    )
}

pub fn attach_v2_routes(router: Router, state: Arc<AppState>) -> Router {
    let web_dir = PathBuf::from(&state.config.web_dir);
    let static_service = ServeDir::new(web_dir);
    let ver_prefix = format!("/app/v/{}", env!("CARGO_PKG_VERSION"));

    let v2_router = Router::new()
        .route("/app", get(app_redirect))
        .route("/app/", get(app_index))
        .nest_service(&ver_prefix, static_service.clone())
        .nest_service("/app/static", static_service)
        .route("/api/v2/boot", post(api_boot_stub))
        .with_state(state);

    router.merge(v2_router)
}
