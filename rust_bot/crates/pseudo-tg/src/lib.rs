pub mod bot_api;
pub mod state;
pub mod ui_api;

use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;
use tower_http::cors::CorsLayer;

pub use state::PseudoTgState;

pub fn build_router(state: Arc<PseudoTgState>) -> Router {
    Router::new()
        .route("/", get(ui_api::serve_ui))
        .route("/ui/state", get(ui_api::get_state))
        .route("/ui/events", get(ui_api::sse_events))
        .route("/ui/send", post(ui_api::ui_send_message))
        .route("/ui/callback", post(ui_api::ui_send_callback))
        .route("/ui/users", post(ui_api::ui_add_user))
        .route("/ui/clear", post(ui_api::ui_clear_chat))
        .route("/ui/sign_init_data", post(ui_api::ui_sign_init_data))
        .route("/media/:id", get(ui_api::serve_media))
        .route("/bot:token/:method", post(bot_api::handle_bot_method))
        .layer(CorsLayer::permissive())
        .with_state(state)
}
