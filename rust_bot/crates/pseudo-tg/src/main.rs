use std::net::SocketAddr;
use std::sync::Arc;

use pseudo_tg::{build_router, PseudoTgState};
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let token = std::env::var("BOT_TOKEN")
        .unwrap_or_else(|_| "123456789:LOCAL_PSEUDO_TG_TEST_TOKEN".to_string());
    let port: u16 = std::env::var("PSEUDO_TG_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8081);
    let host = std::env::var("PSEUDO_TG_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());

    let state = Arc::new(PseudoTgState::new(token));
    let app = build_router(state);

    let addr: SocketAddr = format!("{host}:{port}").parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!("Pseudo-Telegram Web Chat & Bot API listening on http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
