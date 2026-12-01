use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use async_trait::async_trait;
use hmac::{Hmac, Mac};
use kazik_core::backup_system::backup_database;
use kazik_core::handlers::chat_stats::{flush_stats_now, record_chat_message};
use kazik_core::runtime::{create_health_router, RuntimeStatus, TaskSupervisor};
use kazik_core::v2::security::chat_token;
use kazik_core::v2::web_routes::attach_v2_routes;
use kazik_core::{AppState, Config, Dispatcher};
use kazik_db::{init_db, Database, GlobalCache, LocalJsonDb, UserManager};
use kazik_tg::{BotClient, Update};
use pseudo_tg::{build_router, PseudoTgState};
use serde_json::{json, Map, Value};
use sha2::Sha256;
use tokio::net::TcpListener;
use tokio::task::JoinSet;

type HmacSha256 = Hmac<Sha256>;

const TEST_CREATOR_ID: i64 = 5_416_583_030;
const TEST_BOT_TOKEN: &str = "123456:FULL_VERIFY_TOKEN";

#[derive(Default)]
struct FullMetrics {
    users_lists: AtomicUsize,
    stats_lists: AtomicUsize,
    banks_lists: AtomicUsize,
    chats_lists: AtomicUsize,
}

struct InstrumentedLocalDb {
    inner: Arc<LocalJsonDb>,
    fail_429: AtomicBool,
    metrics: FullMetrics,
}

impl InstrumentedLocalDb {
    fn new(inner: Arc<LocalJsonDb>) -> Self {
        Self {
            inner,
            fail_429: AtomicBool::new(false),
            metrics: FullMetrics::default(),
        }
    }

    fn set_fail_429(&self, enabled: bool) {
        self.fail_429.store(enabled, Ordering::SeqCst);
    }

    fn err_429(op: &str, path: &str) -> anyhow::Error {
        anyhow::anyhow!("Firestore {op} {path} failed (429 Too Many Requests): Quota exceeded")
    }
}

#[async_trait]
impl Database for InstrumentedLocalDb {
    async fn get_doc(&self, path: &str) -> Result<Option<Value>> {
        if self.fail_429.load(Ordering::SeqCst) {
            return Err(Self::err_429("GET", path));
        }
        self.inner.get_doc(path).await
    }

    async fn set_doc(&self, path: &str, data: Value, merge: bool) -> Result<()> {
        if self.fail_429.load(Ordering::SeqCst) {
            return Err(Self::err_429("SET", path));
        }
        self.inner.set_doc(path, data, merge).await
    }

    async fn update_doc(&self, path: &str, fields: Map<String, Value>) -> Result<()> {
        if self.fail_429.load(Ordering::SeqCst) {
            return Err(Self::err_429("PATCH", path));
        }
        self.inner.update_doc(path, fields).await
    }

    async fn delete_doc(&self, path: &str) -> Result<()> {
        if self.fail_429.load(Ordering::SeqCst) {
            return Err(Self::err_429("DELETE", path));
        }
        self.inner.delete_doc(path).await
    }

    async fn list_collection(&self, col_path: &str) -> Result<Vec<(String, Value)>> {
        if col_path == "chats" {
            self.metrics.chats_lists.fetch_add(1, Ordering::Relaxed);
        } else if col_path.ends_with("/users") {
            self.metrics.users_lists.fetch_add(1, Ordering::Relaxed);
        } else if col_path.ends_with("/stats") {
            self.metrics.stats_lists.fetch_add(1, Ordering::Relaxed);
        } else if col_path.ends_with("/banks") {
            self.metrics.banks_lists.fetch_add(1, Ordering::Relaxed);
        }
        if self.fail_429.load(Ordering::SeqCst) {
            return Err(Self::err_429("LIST", col_path));
        }
        self.inner.list_collection(col_path).await
    }

    async fn query_gt(
        &self,
        col_path: &str,
        field: &str,
        min_val: f64,
    ) -> Result<Vec<(String, Value)>> {
        if self.fail_429.load(Ordering::SeqCst) {
            return Err(Self::err_429("QUERY_GT", col_path));
        }
        self.inner.query_gt(col_path, field, min_val).await
    }

    async fn query_top_desc(
        &self,
        col_path: &str,
        field: &str,
        limit: usize,
    ) -> Result<Vec<(String, Value)>> {
        if self.fail_429.load(Ordering::SeqCst) {
            return Err(Self::err_429("QUERY_TOP", col_path));
        }
        self.inner.query_top_desc(col_path, field, limit).await
    }

    fn is_local(&self) -> bool {
        true
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(1_760_000_000)
}

fn make_test_config(
    local_db_path: &str,
    telegram_api_url: Option<String>,
    assets_root: &str,
    web_dir: &str,
) -> Config {
    Config {
        bot_token: TEST_BOT_TOKEN.to_string(),
        firebase_key_path: String::new(),
        firebase_json: None,
        db_backend: "local".to_string(),
        local_db_path: local_db_path.to_string(),
        creator_username: "creator_test".to_string(),
        creator_id: TEST_CREATOR_ID,
        creator_ids: [TEST_CREATOR_ID].into_iter().collect(),
        disable_whitelist: false,
        summer_courage_enabled: true,
        summer_win_chance_boost: 15,
        summer_deposit_boost: 0.20,
        api_timeout_seconds: 10,
        api_connect_timeout_seconds: 5,
        api_retry_delay_seconds: 0.2,
        duel_timeout_seconds: 60,
        duel_tax_percent: 0.02,
        min_duel_bet: 50,
        port: 0,
        web_server_host: "127.0.0.1".to_string(),
        telegram_api_url,
        drop_pending_updates: false,
        v2_webapp_url: Some("https://example.test".to_string()),
        v2_app_short_name: "kazik_v2".to_string(),
        v2_max_bet: 50_000_000,
        assets_root: assets_root.to_string(),
        web_dir: web_dir.to_string(),
        enable_admin_eval: false,
    }
}

async fn build_bot_harness(
    db: Arc<dyn Database>,
    with_polling_loop: bool,
) -> (
    String,
    Arc<AppState>,
    Arc<Dispatcher>,
    Arc<RuntimeStatus>,
    reqwest::Client,
) {
    let ptg_state = Arc::new(PseudoTgState::new(TEST_BOT_TOKEN));
    let ptg_router = build_router(Arc::clone(&ptg_state));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind pseudo-tg");
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, ptg_router).await;
    });

    let config = make_test_config("", Some(base_url.clone()), "assets", "v2/web");
    let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
    let cache = Arc::new(GlobalCache::new(60.0, 2048));
    let supervisor = Arc::new(TaskSupervisor::new(1.0, 60.0));
    let runtime_status = Arc::new(RuntimeStatus::new(Arc::clone(&supervisor)));

    let (bot, _) = BotClient::connect_with_fallback(
        TEST_BOT_TOKEN,
        Some(&base_url),
        Duration::from_secs(10),
        Duration::from_secs(5),
        Duration::from_millis(200),
    )
    .await
    .expect("connect bot");
    let bot = Arc::new(bot);

    let state = Arc::new(AppState::new(
        config,
        Arc::clone(&bot),
        Arc::clone(&db),
        Arc::clone(&user_mgr),
        Arc::clone(&cache),
        Arc::clone(&runtime_status),
    ));
    state.v2_links.init(&bot).await;
    let dispatcher = Arc::new(Dispatcher::new(Arc::clone(&state)));

    if with_polling_loop {
        let poll_bot = Arc::clone(&bot);
        let poll_disp = Arc::clone(&dispatcher);
        tokio::spawn(async move {
            let mut offset = 0_i64;
            loop {
                match poll_bot
                    .get_updates(offset, 1, &["message", "callback_query"])
                    .await
                {
                    Ok(updates) => {
                        for u in updates {
                            offset = offset.max(u.update_id + 1);
                            let d = Arc::clone(&poll_disp);
                            tokio::spawn(async move { d.handle_update(u).await });
                        }
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
                }
            }
        });
    }

    (
        base_url,
        state,
        dispatcher,
        runtime_status,
        reqwest::Client::new(),
    )
}

async fn send_ui_msg(
    http: &reqwest::Client,
    base: &str,
    chat_id: i64,
    user_id: i64,
    text: &str,
    reply_to: Option<i64>,
) -> Value {
    http.post(format!("{base}/ui/send"))
        .json(&json!({
            "chat_id": chat_id,
            "user_id": user_id,
            "text": text,
            "reply_to_message_id": reply_to
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn click_ui_cb(
    http: &reqwest::Client,
    base: &str,
    chat_id: i64,
    user_id: i64,
    message_id: i64,
    data: &str,
) {
    http.post(format!("{base}/ui/callback"))
        .json(&json!({
            "chat_id": chat_id,
            "user_id": user_id,
            "message_id": message_id,
            "data": data
        }))
        .send()
        .await
        .unwrap();
}

async fn ui_messages(http: &reqwest::Client, base: &str, chat_id: i64) -> Vec<Value> {
    let st: Value = http
        .get(format!("{base}/ui/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    st["messages"][chat_id.to_string()]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

async fn wait_bot_contains(
    http: &reqwest::Client,
    base: &str,
    chat_id: i64,
    needle: &str,
    after_len: usize,
) -> Value {
    for _ in 0..120 {
        let arr = ui_messages(http, base, chat_id).await;
        if arr.len() > after_len {
            if let Some(found) = arr[after_len..].iter().rev().find(|m| {
                m["from"]["is_bot"].as_bool() == Some(true)
                    && m["text"].as_str().unwrap_or("").contains(needle)
            }) {
                return found.clone();
            }
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    let dump = ui_messages(http, base, chat_id).await;
    panic!("Timed out waiting for bot message containing '{needle}' in chat {chat_id}. Messages: {dump:?}");
}

fn sign_init_data(token: &str, user_id: i64, first_name: &str, start_param: &str) -> String {
    let auth_date = now_unix().to_string();
    let user_json = json!({
        "id": user_id,
        "first_name": first_name,
    })
    .to_string();
    let mut pairs = vec![
        ("auth_date", auth_date.clone()),
        ("start_param", start_param.to_string()),
        ("user", user_json.clone()),
    ];
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let data_check_string = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n");

    let mut secret = HmacSha256::new_from_slice(b"WebAppData").unwrap();
    secret.update(token.as_bytes());
    let mut calc = HmacSha256::new_from_slice(&secret.finalize().into_bytes()).unwrap();
    calc.update(data_check_string.as_bytes());
    let hash = hex::encode(calc.finalize().into_bytes());

    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("auth_date", &auth_date)
        .append_pair("start_param", start_param)
        .append_pair("user", &user_json)
        .append_pair("hash", &hash)
        .finish()
}

#[tokio::test]
async fn verify_http_health_ready_and_v2_miniapp_routes() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("http_v2.json");
    let assets_dir = tmp.path().join("assets");
    let web_dir = tmp.path().join("web");
    std::fs::create_dir_all(&assets_dir).unwrap();
    std::fs::create_dir_all(&web_dir).unwrap();
    std::fs::write(
        web_dir.join("index.html"),
        "<!doctype html><html><body>Kazik __VER__</body></html>",
    )
    .unwrap();

    let ptg_state = Arc::new(PseudoTgState::new(TEST_BOT_TOKEN));
    let ptg_router = build_router(Arc::clone(&ptg_state));
    let ptg_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ptg_url = format!("http://{}", ptg_listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(ptg_listener, ptg_router).await;
    });

    let config = make_test_config(
        db_path.to_str().unwrap(),
        Some(ptg_url.clone()),
        assets_dir.to_str().unwrap(),
        web_dir.to_str().unwrap(),
    );
    let db = init_db("local", &config.local_db_path, "", None).unwrap();
    let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
    let cache = Arc::new(GlobalCache::new(60.0, 1024));
    let supervisor = Arc::new(TaskSupervisor::new(1.0, 60.0));
    let runtime_status = Arc::new(RuntimeStatus::new(Arc::clone(&supervisor)));
    let (bot, _) = BotClient::connect_with_fallback(
        TEST_BOT_TOKEN,
        Some(&ptg_url),
        Duration::from_secs(10),
        Duration::from_secs(5),
        Duration::from_millis(200),
    )
    .await
    .unwrap();
    let state = Arc::new(AppState::new(
        config,
        Arc::new(bot),
        Arc::clone(&db),
        Arc::clone(&user_mgr),
        Arc::clone(&cache),
        Arc::clone(&runtime_status),
    ));

    let health_router = create_health_router(Arc::clone(&runtime_status), &state.config.assets_root);
    let app_router = attach_v2_routes(health_router, Arc::clone(&state));
    let web_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web_base = format!("http://{}", web_listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(web_listener, app_router).await;
    });

    let no_redirect = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    // Before ready=true -> /health & /ready return 503 not_ready
    let r_health_unready = no_redirect.get(format!("{web_base}/health")).send().await.unwrap();
    assert_eq!(r_health_unready.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
    let j_unready: Value = r_health_unready.json().await.unwrap();
    assert_eq!(j_unready["status"], "not_ready");

    let r_ready_unready = no_redirect.get(format!("{web_base}/ready")).send().await.unwrap();
    assert_eq!(r_ready_unready.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);

    // Mark ready=true -> /, /health, /ready return 200 ok
    runtime_status.set_ready(true);
    let r_live = no_redirect.get(format!("{web_base}/")).send().await.unwrap();
    assert_eq!(r_live.status(), reqwest::StatusCode::OK);
    let j_live: Value = r_live.json().await.unwrap();
    assert_eq!(j_live["status"], "alive");

    let r_health = no_redirect.get(format!("{web_base}/health")).send().await.unwrap();
    assert_eq!(r_health.status(), reqwest::StatusCode::OK);
    let j_health: Value = r_health.json().await.unwrap();
    assert_eq!(j_health["status"], "ok");

    let r_ready = no_redirect.get(format!("{web_base}/ready")).send().await.unwrap();
    assert_eq!(r_ready.status(), reqwest::StatusCode::OK);

    // /app redirects cleanly, /app/ serves HTML with version substituted and CSP header
    let r_app_redir = no_redirect.get(format!("{web_base}/app")).send().await.unwrap();
    assert!(r_app_redir.status().is_redirection());
    assert_eq!(
        r_app_redir.headers().get("location").and_then(|v| v.to_str().ok()),
        Some("/app/")
    );

    let r_app_index = no_redirect.get(format!("{web_base}/app/")).send().await.unwrap();
    assert_eq!(r_app_index.status(), reqwest::StatusCode::OK);
    assert!(r_app_index.headers().contains_key("content-security-policy"));
    let html = r_app_index.text().await.unwrap();
    assert!(html.contains("Kazik 0.1.0"));
    assert!(!html.contains("__VER__"));

    let chat_id = -100_801_i64;
    let uid = 50_001_i64;
    let tok = chat_token(TEST_BOT_TOKEN, chat_id);
    let init_user = sign_init_data(TEST_BOT_TOKEN, uid, "Alice", &tok);
    let init_creator = sign_init_data(TEST_BOT_TOKEN, TEST_CREATOR_ID, "Creator", &tok);

    // 1. Missing X-Telegram-Init-Data -> 401
    let r_noauth = no_redirect
        .post(format!("{web_base}/api/v2/boot"))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(r_noauth.status(), reqwest::StatusCode::UNAUTHORIZED);
    let j_noauth: Value = r_noauth.json().await.unwrap();
    assert_eq!(j_noauth["error"], "auth");

    // 2. Bad chat token -> 400
    let r_badtok = no_redirect
        .post(format!("{web_base}/api/v2/boot"))
        .header("X-Telegram-Init-Data", &init_user)
        .json(&json!({ "c": "привет:bad" }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_badtok.status(), reqwest::StatusCode::BAD_REQUEST);
    let j_badtok: Value = r_badtok.json().await.unwrap();
    assert_eq!(j_badtok["error"], "bad_chat_token");

    // 3. V2 disabled in chat -> 403
    let r_dis = no_redirect
        .post(format!("{web_base}/api/v2/boot"))
        .header("X-Telegram-Init-Data", &init_user)
        .json(&json!({ "c": &tok }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_dis.status(), reqwest::StatusCode::FORBIDDEN);
    let j_dis: Value = r_dis.json().await.unwrap();
    assert_eq!(j_dis["error"], "v2_disabled");

    // 4. Enable V2 and seed balance -> 200 ok
    state
        .v2_settings
        .set_enabled(&state.db, chat_id, true, TEST_CREATOR_ID)
        .await
        .unwrap();
    state
        .user_mgr
        .update_user_field(chat_id, uid, "balance", json!(12_345))
        .await
        .unwrap();
    let r_ok = no_redirect
        .post(format!("{web_base}/api/v2/boot"))
        .header("X-Telegram-Init-Data", &init_user)
        .json(&json!({ "c": &tok }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_ok.status(), reqwest::StatusCode::OK);
    let j_ok: Value = r_ok.json().await.unwrap();
    assert_eq!(j_ok["ok"], true);
    assert_eq!(j_ok["chat_id"], chat_id);
    assert_eq!(j_ok["user"]["balance"], 12_345);

    // 5. Ban chat -> normal user blocked (403 chat_banned), creator allowed (200 ok)
    state.ban_chat(chat_id).await;
    let r_banned_chat = no_redirect
        .post(format!("{web_base}/api/v2/boot"))
        .header("X-Telegram-Init-Data", &init_user)
        .json(&json!({ "c": &tok }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_banned_chat.status(), reqwest::StatusCode::FORBIDDEN);
    let j_banned_chat: Value = r_banned_chat.json().await.unwrap();
    assert_eq!(j_banned_chat["error"], "chat_banned");

    let r_creator_bypass = no_redirect
        .post(format!("{web_base}/api/v2/boot"))
        .header("X-Telegram-Init-Data", &init_creator)
        .json(&json!({ "c": &tok }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_creator_bypass.status(), reqwest::StatusCode::OK);

    // 6. Unban chat, ban user -> 403 banned
    state.unban_chat(chat_id).await;
    state
        .user_mgr
        .update_user_field(chat_id, uid, "is_banned", json!(true))
        .await
        .unwrap();
    let r_banned_user = no_redirect
        .post(format!("{web_base}/api/v2/boot"))
        .header("X-Telegram-Init-Data", &init_user)
        .json(&json!({ "c": &tok }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_banned_user.status(), reqwest::StatusCode::FORBIDDEN);
    let j_banned_user: Value = r_banned_user.json().await.unwrap();
    assert_eq!(j_banned_user["error"], "banned");
}

#[tokio::test]
async fn verify_concurrency_anti_dupe_pay_bank_bonus() {
    let tmp = tempfile::tempdir().unwrap();
    let local_db = Arc::new(LocalJsonDb::open(tmp.path().join("concurrency.json")).unwrap());
    let db_dyn: Arc<dyn Database> = local_db;
    let (_base, state, dispatcher, _rt, _http) = build_bot_harness(db_dyn, false).await;

    let chat_id = -100_901_i64;
    let alice = 60_001_i64;
    let bob = 60_002_i64;
    let banker = 60_003_i64;
    let charlie = 60_004_i64;

    state
        .db
        .set_doc(
            "bot_settings/whitelist",
            json!({ "allowed_chats": { "-100901": "Race Chat" } }),
            false,
        )
        .await
        .unwrap();
    state
        .db
        .set_doc("bot_settings/economy", json!({ "tax": 10 }), false)
        .await
        .unwrap();

    // A. Concurrent /pay 1000 (10% tax => total_cost = 1100; Alice starts with exactly 1100)
    state
        .user_mgr
        .set_in_cache(
            chat_id,
            alice,
            json!({ "user_id": alice, "chat_id": chat_id, "balance": 1_100, "full_name": "Alice" }),
        )
        .await;
    state.user_mgr.mark_dirty(chat_id, alice);
    state
        .user_mgr
        .set_in_cache(
            chat_id,
            bob,
            json!({ "user_id": bob, "chat_id": chat_id, "balance": 0, "full_name": "Bob" }),
        )
        .await;
    state.user_mgr.mark_dirty(chat_id, bob);
    let _ = state.user_mgr.flush_user_data_blocking().await;

    let mut pay_set = JoinSet::new();
    for i in 0..6_i64 {
        let disp = Arc::clone(&dispatcher);
        let upd: Update = serde_json::from_value(json!({
            "update_id": 1000 + i,
            "message": {
                "message_id": 500 + i,
                "date": now_unix(),
                "chat": { "id": chat_id, "type": "supergroup", "title": "Race Chat" },
                "from": { "id": alice, "is_bot": false, "first_name": "Alice" },
                "text": "/pay 1000",
                "reply_to_message": {
                    "message_id": 400,
                    "date": now_unix(),
                    "chat": { "id": chat_id, "type": "supergroup", "title": "Race Chat" },
                    "from": { "id": bob, "is_bot": false, "first_name": "Bob" },
                    "text": "hi"
                }
            }
        }))
        .unwrap();
        pay_set.spawn(async move { disp.handle_update(upd).await });
    }
    while let Some(res) = pay_set.join_next().await {
        res.unwrap();
    }
    let _ = state.user_mgr.flush_user_data_blocking().await;

    let alice_after_pay = state.user_mgr.get_user_data(chat_id, alice, None, None).await.unwrap();
    let bob_after_pay = state.user_mgr.get_user_data(chat_id, bob, None, None).await.unwrap();
    let alice_b1 = alice_after_pay["balance"].as_i64().unwrap();
    let bob_b1 = bob_after_pay["balance"].as_i64().unwrap();
    assert_eq!(alice_b1, 0, "Only one /pay 1000 must succeed from 1100 balance");
    assert_eq!(bob_b1, 1_000, "Recipient must receive exactly 1000 once");

    // B. Concurrent /bank deposit 1000 RaceBank
    state
        .db
        .set_doc(
            &format!("chats/{chat_id}/banks/{banker}"),
            json!({
                "banker_id": banker,
                "name": "RaceBank",
                "capital": 5_000_i64,
                "deposit_rate": 5.0,
                "loan_rate": 10.0,
                "owner_id": banker
            }),
            false,
        )
        .await
        .unwrap();
    state
        .user_mgr
        .update_user_field(chat_id, alice, "balance", json!(1_000))
        .await
        .unwrap();

    let mut bank_set = JoinSet::new();
    for i in 0..6_i64 {
        let disp = Arc::clone(&dispatcher);
        let upd: Update = serde_json::from_value(json!({
            "update_id": 2000 + i,
            "message": {
                "message_id": 600 + i,
                "date": now_unix(),
                "chat": { "id": chat_id, "type": "supergroup", "title": "Race Chat" },
                "from": { "id": alice, "is_bot": false, "first_name": "Alice" },
                "text": "/bank deposit 1000 RaceBank"
            }
        }))
        .unwrap();
        bank_set.spawn(async move { disp.handle_update(upd).await });
    }
    while let Some(res) = bank_set.join_next().await {
        res.unwrap();
    }
    let _ = state.user_mgr.flush_user_data_blocking().await;

    let alice_after_bank = state.user_mgr.get_user_data(chat_id, alice, None, None).await.unwrap();
    let alice_b2 = alice_after_bank["balance"].as_i64().unwrap();
    let alice_dep = alice_after_bank["bank_deposit"].as_i64().unwrap_or(0);
    let bank_doc = state
        .db
        .get_doc(&format!("chats/{chat_id}/banks/{banker}"))
        .await
        .unwrap()
        .unwrap();
    let bank_cap = bank_doc["capital"].as_i64().unwrap();
    assert_eq!(alice_b2, 0, "Balance after single deposit must be 0");
    assert_eq!(alice_dep, 1_000, "Only one 1000 deposit may apply");
    assert_eq!(bank_cap, 6_000, "Bank capital must equal 5000 + 1000");

    // C. Concurrent claim_bonus_ callbacks (BASE_BONUS = 150)
    state
        .user_mgr
        .set_in_cache(
            chat_id,
            charlie,
            json!({
                "user_id": charlie,
                "chat_id": chat_id,
                "balance": 500_i64,
                "last_bonus_time": 0.0,
                "last_daily_time": 0.0,
                "inventory": {},
                "full_name": "Charlie"
            }),
        )
        .await;
    state.user_mgr.mark_dirty(chat_id, charlie);
    let _ = state.user_mgr.flush_user_data_blocking().await;

    let mut bonus_set = JoinSet::new();
    for i in 0..5_i64 {
        let disp = Arc::clone(&dispatcher);
        let upd: Update = serde_json::from_value(json!({
            "update_id": 3000 + i,
            "callback_query": {
                "id": format!("cb_bonus_{i}"),
                "from": { "id": charlie, "is_bot": false, "first_name": "Charlie" },
                "message": {
                    "message_id": 700,
                    "date": now_unix(),
                    "chat": { "id": chat_id, "type": "supergroup", "title": "Race Chat" },
                    "text": "Нажмите кнопку"
                },
                "chat_instance": "bonus_inst",
                "data": format!("claim_bonus_{charlie}_sec12345678")
            }
        }))
        .unwrap();
        bonus_set.spawn(async move { disp.handle_update(upd).await });
    }
    while let Some(res) = bonus_set.join_next().await {
        res.unwrap();
    }
    let _ = state.user_mgr.flush_user_data_blocking().await;

    let charlie_after = state.user_mgr.get_user_data(chat_id, charlie, None, None).await.unwrap();
    assert_eq!(
        charlie_after["balance"].as_i64(),
        Some(650),
        "Concurrent claim_bonus_ must grant BASE_BONUS (150) exactly once"
    );
    assert!(charlie_after["last_bonus_time"].as_f64().unwrap_or(0.0) > 0.0);
}

#[tokio::test]
async fn verify_quota_caching_bank_top_username_and_backup_429() {
    let tmp = tempfile::tempdir().unwrap();
    let local_db = Arc::new(LocalJsonDb::open(tmp.path().join("quota_full.json")).unwrap());
    let db = Arc::new(InstrumentedLocalDb::new(Arc::clone(&local_db)));
    let db_dyn: Arc<dyn Database> = Arc::clone(&db) as Arc<dyn Database>;

    let (base, state, _disp, _rt, http) = build_bot_harness(db_dyn, true).await;

    let chat_id = -100_902_i64;
    let chat_hit = -100_912_i64;
    let banker = 70_001_i64;
    let dep_uid = 70_002_i64;

    db.inner
        .set_doc(
            "bot_settings/whitelist",
            json!({
                "allowed_chats": {
                    "-100902": "Cache Chat",
                    "-100912": "Username Hit Chat"
                }
            }),
            false,
        )
        .await
        .unwrap();

    db.inner
        .set_doc(
            &format!("chats/{chat_id}/banks/{banker}"),
            json!({
                "banker_id": banker,
                "name": "CacheBank",
                "capital": 50_000_i64,
                "deposit_rate": 5.0,
                "loan_rate": 10.0,
                "owner_id": banker
            }),
            false,
        )
        .await
        .unwrap();

    db.inner
        .set_doc(
            &format!("chats/{chat_id}/users/{banker}"),
            json!({
                "user_id": banker,
                "chat_id": chat_id,
                "balance": 10_000_i64,
                "is_banker": true,
                "full_name": "Banker"
            }),
            false,
        )
        .await
        .unwrap();

    db.inner
        .set_doc(
            &format!("chats/{chat_id}/users/{dep_uid}"),
            json!({
                "user_id": dep_uid,
                "chat_id": chat_id,
                "balance": 5_000_i64,
                "bank_name": banker.to_string(),
                "bank_deposit": 4_000_i64,
                "debts": { format!("bank_{banker}_9999999999"): 500_i64 },
                "full_name": "Depositor"
            }),
            false,
        )
        .await
        .unwrap();

    // 1. /bank_stats caching across main, repeat, deps, and loans callbacks
    let users_before_bank = db.metrics.users_lists.load(Ordering::Relaxed);
    let b1 = ui_messages(&http, &base, chat_id).await.len();
    send_ui_msg(&http, &base, chat_id, banker, "/bank_stats", None).await;
    let panel1 = wait_bot_contains(&http, &base, chat_id, "Панель управления банком:", b1).await;
    let panel_mid = panel1["message_id"].as_i64().unwrap();

    let b2 = ui_messages(&http, &base, chat_id).await.len();
    send_ui_msg(&http, &base, chat_id, banker, "/bank_stats", None).await;
    wait_bot_contains(&http, &base, chat_id, "Панель управления банком:", b2).await;

    click_ui_cb(&http, &base, chat_id, banker, panel_mid, &format!("bstat_deps_{banker}")).await;
    wait_bot_contains(&http, &base, chat_id, "Топ вкладчиков банка", 0).await;

    click_ui_cb(&http, &base, chat_id, banker, panel_mid, &format!("bstat_loans_{banker}")).await;
    wait_bot_contains(&http, &base, chat_id, "Топ должников банка", 0).await;

    let users_after_bank = db.metrics.users_lists.load(Ordering::Relaxed);
    assert!(
        users_after_bank - users_before_bank <= 1,
        "Expected <= 1 users list scan across 4 /bank_stats views, got {}",
        users_after_bank - users_before_bank
    );

    // 2. /top caching + RAM delta overlay without extra stats list scan
    db.inner
        .set_doc(
            &format!("chats/{chat_id}/stats/101"),
            json!({
                "full_name": "FlushedUser",
                "week": 5,
                "all_time": 5,
                "join_date": 1_700_000_000
            }),
            false,
        )
        .await
        .unwrap();

    let stats_before = db.metrics.stats_lists.load(Ordering::Relaxed);
    let t1 = ui_messages(&http, &base, chat_id).await.len();
    send_ui_msg(&http, &base, chat_id, banker, "/top", None).await;
    wait_bot_contains(&http, &base, chat_id, "FlushedUser", t1).await;
    let stats_after_first = db.metrics.stats_lists.load(Ordering::Relaxed);
    assert_eq!(stats_after_first - stats_before, 1);

    // Record 3 RAM-only messages (no DB flush) -> /top must show RamOnlyUser with 0 new stats scans
    for _ in 0..3 {
        record_chat_message(&state, chat_id, 102, "RamOnlyUser", false);
    }
    let t2 = ui_messages(&http, &base, chat_id).await.len();
    send_ui_msg(&http, &base, chat_id, banker, "/top", None).await;
    let top2 = wait_bot_contains(&http, &base, chat_id, "RamOnlyUser", t2).await;
    assert!(top2["text"].as_str().unwrap_or("").contains("3 сообщ."));
    let stats_after_second = db.metrics.stats_lists.load(Ordering::Relaxed);
    assert_eq!(stats_after_second, stats_after_first);

    // 3. Username lookup negative miss cache + positive index cache
    let um_miss_before = db.metrics.users_lists.load(Ordering::Relaxed);
    for _ in 0..4 {
        assert_eq!(
            state.user_mgr.find_user_by_username(chat_id, "ghost_nobody").await,
            None
        );
    }
    let um_miss_after = db.metrics.users_lists.load(Ordering::Relaxed);
    assert!(
        um_miss_after - um_miss_before <= 1,
        "Expected <= 1 users list scan across 4 misses, got {}",
        um_miss_after - um_miss_before
    );

    db.inner
        .set_doc(
            &format!("chats/{chat_hit}/users/103"),
            json!({ "user_id": 103, "username": "Real_Alice", "balance": 500 }),
            false,
        )
        .await
        .unwrap();
    let um_hit_before = db.metrics.users_lists.load(Ordering::Relaxed);
    assert_eq!(
        state.user_mgr.find_user_by_username(chat_hit, "@real_alice").await,
        Some(103)
    );
    assert_eq!(
        state.user_mgr.find_user_by_username(chat_hit, "real_alice").await,
        Some(103)
    );
    let um_hit_after = db.metrics.users_lists.load(Ordering::Relaxed);
    assert_eq!(um_hit_after - um_hit_before, 1);

    // 4. backup_database aborts cleanly on 429 and creates no backups
    db.set_fail_429(true);
    let backup_res = backup_database(&state).await;
    assert!(backup_res.is_err(), "Expected backup_database to abort on 429");
    let err_msg = backup_res.unwrap_err();
    assert!(
        err_msg.contains("429") || err_msg.to_lowercase().contains("quota"),
        "Unexpected backup error: {err_msg}"
    );
    db.set_fail_429(false);
    let backups = db.inner.list_collection("backups").await.unwrap_or_default();
    assert!(backups.is_empty(), "No partial backup docs should be written on 429");
}

#[tokio::test]
async fn verify_access_controls_maintenance_banned_pm_and_bannedchats_list() {
    let tmp = tempfile::tempdir().unwrap();
    let local_db = Arc::new(LocalJsonDb::open(tmp.path().join("access.json")).unwrap());
    let db_dyn: Arc<dyn Database> = local_db;
    let (base, state, _disp, _rt, http) = build_bot_harness(db_dyn, true).await;

    let chat_id = -100_903_i64;
    let alice = 80_001_i64;

    state
        .db
        .set_doc(
            "bot_settings/whitelist",
            json!({ "allowed_chats": { "-100903": "Access Group" } }),
            false,
        )
        .await
        .unwrap();
    state
        .db
        .set_doc(
            &format!("user_mappings/{alice}"),
            json!({ "primary_chat": chat_id }),
            false,
        )
        .await
        .unwrap();
    state.user_mgr.set_user_primary_chat_cached(alice, chat_id);

    // 1. Creator bans -100903 in PM, checks /bannedchats, Alice blocked in PM
    let pm_c1 = ui_messages(&http, &base, TEST_CREATOR_ID).await.len();
    send_ui_msg(&http, &base, TEST_CREATOR_ID, TEST_CREATOR_ID, &format!("/banchat {chat_id}"), None).await;
    wait_bot_contains(&http, &base, TEST_CREATOR_ID, "добавлена в бан-лист", pm_c1).await;

    let pm_c2 = ui_messages(&http, &base, TEST_CREATOR_ID).await.len();
    send_ui_msg(&http, &base, TEST_CREATOR_ID, TEST_CREATOR_ID, "/bannedchats", None).await;
    wait_bot_contains(&http, &base, TEST_CREATOR_ID, "-100903", pm_c2).await;

    let pm_a1 = ui_messages(&http, &base, alice).await.len();
    send_ui_msg(&http, &base, alice, alice, "/profile", None).await;
    wait_bot_contains(&http, &base, alice, "привязанная группа заблокирована", pm_a1).await;

    // 2. Creator unbans -100903 -> group works again
    let pm_c3 = ui_messages(&http, &base, TEST_CREATOR_ID).await.len();
    send_ui_msg(&http, &base, TEST_CREATOR_ID, TEST_CREATOR_ID, &format!("/unbanchat {chat_id}"), None).await;
    wait_bot_contains(&http, &base, TEST_CREATOR_ID, "разбанена", pm_c3).await;

    // 3. Maintenance mode: blocks normal user in group, allows creator, restores on disable
    state
        .db
        .set_doc("bot_settings/maintenance", json!({ "active": true }), false)
        .await
        .unwrap();
    state.cache.delete("maintenance_mode");

    let g1 = ui_messages(&http, &base, chat_id).await.len();
    send_ui_msg(&http, &base, chat_id, alice, "/profile", None).await;
    wait_bot_contains(&http, &base, chat_id, "техническом обслуживании", g1).await;

    let g2 = ui_messages(&http, &base, chat_id).await.len();
    send_ui_msg(&http, &base, chat_id, TEST_CREATOR_ID, "/profile", None).await;
    wait_bot_contains(&http, &base, chat_id, "Профиль", g2).await;

    state
        .db
        .set_doc("bot_settings/maintenance", json!({ "active": false }), false)
        .await
        .unwrap();
    state.cache.delete("maintenance_mode");

    let g3 = ui_messages(&http, &base, chat_id).await.len();
    send_ui_msg(&http, &base, chat_id, alice, "/profile", None).await;
    wait_bot_contains(&http, &base, chat_id, "Профиль", g3).await;
}

#[tokio::test]
async fn verify_local_db_persistence_across_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("persist_restart.json");
    let chat_id = -100_904_i64;
    let banned_cid = -100_999_i64;
    let uid = 90_001_i64;

    // Session 1: write state, flush, and drop everything
    {
        let ptg_state = Arc::new(PseudoTgState::new(TEST_BOT_TOKEN));
        let ptg_router = build_router(Arc::clone(&ptg_state));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ptg_url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, ptg_router).await;
        });

        let config = make_test_config(db_path.to_str().unwrap(), Some(ptg_url.clone()), "assets", "v2/web");
        let db = init_db("local", &config.local_db_path, "", None).unwrap();
        let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
        let cache = Arc::new(GlobalCache::new(60.0, 1024));
        let supervisor = Arc::new(TaskSupervisor::new(1.0, 60.0));
        let runtime_status = Arc::new(RuntimeStatus::new(Arc::clone(&supervisor)));
        let (bot, _) = BotClient::connect_with_fallback(
            TEST_BOT_TOKEN,
            Some(&ptg_url),
            Duration::from_secs(10),
            Duration::from_secs(5),
            Duration::from_millis(200),
        )
        .await
        .unwrap();
        let state = Arc::new(AppState::new(
            config,
            Arc::new(bot),
            Arc::clone(&db),
            Arc::clone(&user_mgr),
            Arc::clone(&cache),
            Arc::clone(&runtime_status),
        ));

        state.add_to_whitelist(chat_id, "Persist Chat").await;
        state.ban_chat(banned_cid).await;
        state
            .user_mgr
            .update_user_field(chat_id, uid, "balance", json!(77_777))
            .await
            .unwrap();
        state
            .user_mgr
            .add_item_to_inventory(chat_id, uid, "sword", 2, false)
            .await
            .unwrap();
        for _ in 0..4 {
            record_chat_message(&state, chat_id, uid, "PersistUser", false);
        }
        flush_stats_now(&state).await;
        let _ = state.user_mgr.flush_user_data_blocking().await;
    }

    // Session 2: reopen fresh LocalJsonDb & AppState from disk and verify everything persisted
    let db2 = init_db("local", db_path.to_str().unwrap(), "", None).unwrap();
    let user_mgr2 = Arc::new(UserManager::new(Arc::clone(&db2)));
    let cache2 = Arc::new(GlobalCache::new(60.0, 1024));
    let supervisor2 = Arc::new(TaskSupervisor::new(1.0, 60.0));
    let runtime_status2 = Arc::new(RuntimeStatus::new(Arc::clone(&supervisor2)));
    let config2 = make_test_config(db_path.to_str().unwrap(), None, "assets", "v2/web");

    let ptg_state2 = Arc::new(PseudoTgState::new(TEST_BOT_TOKEN));
    let ptg_router2 = build_router(Arc::clone(&ptg_state2));
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ptg_url2 = format!("http://{}", listener2.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener2, ptg_router2).await;
    });
    let (bot2, _) = BotClient::connect_with_fallback(
        TEST_BOT_TOKEN,
        Some(&ptg_url2),
        Duration::from_secs(10),
        Duration::from_secs(5),
        Duration::from_millis(200),
    )
    .await
    .unwrap();
    let state2 = Arc::new(AppState::new(
        config2,
        Arc::new(bot2),
        Arc::clone(&db2),
        Arc::clone(&user_mgr2),
        Arc::clone(&cache2),
        Arc::clone(&runtime_status2),
    ));

    let u2 = state2.user_mgr.get_user_data(chat_id, uid, None, None).await.unwrap();
    assert_eq!(u2["balance"].as_i64(), Some(77_777));
    assert_eq!(u2["inventory"]["sword"].as_i64(), Some(2));

    let wl2 = state2.get_whitelist(false).await;
    assert_eq!(wl2.get(&chat_id).map(String::as_str), Some("Persist Chat"));

    let banned2 = state2.get_banned_chats(false).await;
    assert!(banned2.contains(&banned_cid));

    let stats2 = state2
        .db
        .get_doc(&format!("chats/{chat_id}/stats/{uid}"))
        .await
        .unwrap()
        .expect("stats doc persisted");
    assert_eq!(stats2["week"].as_i64(), Some(4));
    assert_eq!(stats2["all_time"].as_i64(), Some(4));
}
