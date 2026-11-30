use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use kazik_core::handlers::chat_stats::{flush_stats_now, record_chat_message};
use kazik_core::lock_system::get_locked_chats;
use kazik_core::runtime::{RuntimeStatus, TaskSupervisor};
use kazik_core::{AppState, Config, Dispatcher};
use kazik_db::{Database, GlobalCache, LocalJsonDb, UserManager};
use kazik_tg::BotClient;
use pseudo_tg::{build_router, PseudoTgState};
use serde_json::{json, Map, Value};

#[derive(Default)]
struct DbMetrics {
    total_gets: AtomicUsize,
    total_sets: AtomicUsize,
    list_chats: AtomicUsize,
    user_list_queries: AtomicUsize,
    top_queries: AtomicUsize,
    stats_gets: AtomicUsize,
    user_mapping_gets: AtomicUsize,
    user_mapping_sets: AtomicUsize,
    whitelist_gets: AtomicUsize,
    whitelist_sets: AtomicUsize,
}

struct InstrumentedDb {
    inner: Arc<LocalJsonDb>,
    fail_429: AtomicBool,
    metrics: DbMetrics,
}

impl InstrumentedDb {
    fn new(inner: Arc<LocalJsonDb>) -> Self {
        Self {
            inner,
            fail_429: AtomicBool::new(false),
            metrics: DbMetrics::default(),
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
impl Database for InstrumentedDb {
    async fn get_doc(&self, path: &str) -> Result<Option<Value>> {
        self.metrics.total_gets.fetch_add(1, Ordering::Relaxed);
        if path.contains("/stats/") {
            self.metrics.stats_gets.fetch_add(1, Ordering::Relaxed);
        }
        if path.starts_with("user_mappings/") {
            self.metrics
                .user_mapping_gets
                .fetch_add(1, Ordering::Relaxed);
        } else if path == "bot_settings/whitelist" {
            self.metrics.whitelist_gets.fetch_add(1, Ordering::Relaxed);
        }
        if self.fail_429.load(Ordering::SeqCst) {
            return Err(Self::err_429("GET", path));
        }
        self.inner.get_doc(path).await
    }

    async fn set_doc(&self, path: &str, data: Value, merge: bool) -> Result<()> {
        self.metrics.total_sets.fetch_add(1, Ordering::Relaxed);
        if path.starts_with("user_mappings/") {
            self.metrics
                .user_mapping_sets
                .fetch_add(1, Ordering::Relaxed);
        } else if path == "bot_settings/whitelist" {
            self.metrics.whitelist_sets.fetch_add(1, Ordering::Relaxed);
        }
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
            self.metrics.list_chats.fetch_add(1, Ordering::Relaxed);
        } else if col_path.ends_with("/users") {
            self.metrics.user_list_queries.fetch_add(1, Ordering::Relaxed);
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
        self.metrics.top_queries.fetch_add(1, Ordering::Relaxed);
        if self.fail_429.load(Ordering::SeqCst) {
            return Err(Self::err_429("QUERY_TOP", col_path));
        }
        self.inner.query_top_desc(col_path, field, limit).await
    }

    fn is_local(&self) -> bool {
        true
    }
}

async fn send_ui_msg(
    http: &reqwest::Client,
    base: &str,
    chat_id: i64,
    user_id: i64,
    text: &str,
) -> Value {
    http.post(format!("{base}/ui/send"))
        .json(&json!({
            "chat_id": chat_id,
            "user_id": user_id,
            "text": text,
            "reply_to_message_id": Value::Null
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

fn message_matches(m: &Value, needle: &str) -> bool {
    if m["from"]["is_bot"].as_bool() != Some(true) {
        return false;
    }
    if m["text"].as_str().unwrap_or("").contains(needle) {
        return true;
    }
    if let Some(rows) = m["reply_markup"]["inline_keyboard"].as_array() {
        for row in rows {
            if let Some(cols) = row.as_array() {
                for btn in cols {
                    if btn["text"].as_str().unwrap_or("").contains(needle)
                        || btn["callback_data"].as_str().unwrap_or("").contains(needle)
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

async fn wait_bot_contains(
    http: &reqwest::Client,
    base: &str,
    chat_id: i64,
    needle: &str,
) -> Value {
    for _ in 0..100 {
        let st: Value = http
            .get(format!("{base}/ui/state"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(arr) = st["messages"][chat_id.to_string()].as_array() {
            if let Some(found) = arr.iter().rev().find(|m| message_matches(m, needle)) {
                return found.clone();
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("Timed out waiting for bot message containing: {needle}");
}

async fn setup_test_bot(
    token: &str,
    db: Arc<InstrumentedDb>,
    disable_whitelist: bool,
) -> (String, Arc<AppState>, reqwest::Client) {
    let ptg_state = Arc::new(PseudoTgState::new(token));
    let ptg_router = build_router(Arc::clone(&ptg_state));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    tokio::spawn(async move {
        axum::serve(listener, ptg_router).await.unwrap();
    });

    let mut config = Config::from_env().unwrap();
    config.bot_token = token.to_string();
    config.db_backend = "local".to_string();
    config.telegram_api_url = Some(base_url.clone());
    config.disable_whitelist = disable_whitelist;
    config.creator_id = 5416583030;
    config.creator_ids = [5416583030].into_iter().collect();

    let db_dyn: Arc<dyn Database> = db;
    let user_mgr = Arc::new(UserManager::new(Arc::clone(&db_dyn)));
    let cache = Arc::new(GlobalCache::new(60.0, 1024));
    let supervisor = Arc::new(TaskSupervisor::new(1.0, 60.0));
    let runtime_status = Arc::new(RuntimeStatus::new(Arc::clone(&supervisor)));

    let (bot, _) = BotClient::connect_with_fallback(
        token,
        Some(&base_url),
        Duration::from_secs(10),
        Duration::from_secs(5),
        Duration::from_secs(1),
    )
    .await
    .unwrap();
    let bot = Arc::new(bot);
    let state = Arc::new(AppState::new(
        config,
        Arc::clone(&bot),
        Arc::clone(&db_dyn),
        Arc::clone(&user_mgr),
        Arc::clone(&cache),
        Arc::clone(&runtime_status),
    ));
    state.v2_links.init(&bot).await;

    let dispatcher = Arc::new(Dispatcher::new(Arc::clone(&state)));
    let bot_poll = Arc::clone(&bot);
    let disp_poll = Arc::clone(&dispatcher);
    tokio::spawn(async move {
        let mut offset = 0;
        loop {
            if let Ok(updates) = bot_poll
                .get_updates(offset, 1, &["message", "callback_query"])
                .await
            {
                for u in updates {
                    offset = offset.max(u.update_id + 1);
                    let d = Arc::clone(&disp_poll);
                    tokio::spawn(async move { d.handle_update(u).await });
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });

    (base_url, state, reqwest::Client::new())
}

#[tokio::test]
async fn quota_budget_under_group_chatter_and_commands() {
    let dir = tempfile::tempdir().unwrap();
    let local_db = LocalJsonDb::open(dir.path().join("quota_db.json")).unwrap();
    let db = Arc::new(InstrumentedDb::new(Arc::new(local_db)));

    let chat_id = -1002321279920_i64;
    db.inner
        .set_doc(
            "bot_settings/whitelist",
            json!({ "allowed_chats": { "-1002321279920": "Тест-Группа" } }),
            false,
        )
        .await
        .unwrap();

    let (base_url, state, http) =
        setup_test_bot("123456:QUOTA_TEST_TOKEN", Arc::clone(&db), false).await;

    // Simulate 40 normal non-command group messages across 4 users
    for uid in [10001_i64, 10002, 10003, 10004] {
        for round in 0..10 {
            send_ui_msg(&http, &base_url, chat_id, uid, &format!("обычный чат {round}")).await;
        }
    }

    // Real commands from group
    send_ui_msg(&http, &base_url, chat_id, 10001, "/bonus@KazikTaniBaniGame").await;
    wait_bot_contains(&http, &base_url, chat_id, "Забрать бонус").await;

    send_ui_msg(&http, &base_url, chat_id, 10002, "Престиж").await;
    wait_bot_contains(&http, &base_url, chat_id, "СИСТЕМА ПРЕСТИЖА").await;

    send_ui_msg(&http, &base_url, chat_id, 10003, "/profile").await;
    wait_bot_contains(&http, &base_url, chat_id, "Профиль").await;

    send_ui_msg(&http, &base_url, chat_id, 10004, "/bug тест бюджета квоты").await;
    wait_bot_contains(
        &http,
        &base_url,
        chat_id,
        "(если шуточные репорты, то вы получите варн)",
    )
    .await;
    wait_bot_contains(&http, &base_url, state.config.creator_id, "тест бюджета квоты").await;

    // Allow spawned user_mappings sync tasks to complete before reading metrics
    tokio::time::sleep(Duration::from_millis(120)).await;

    // Trigger scabies scan and periodic flushes
    let _ = state.user_mgr.cached_scabies_candidates().await;
    flush_stats_now(&state).await;
    let _ = state.user_mgr.flush_user_data().await;

    let list_chats = db.metrics.list_chats.load(Ordering::Relaxed);
    let um_gets = db.metrics.user_mapping_gets.load(Ordering::Relaxed);
    let um_sets = db.metrics.user_mapping_sets.load(Ordering::Relaxed);
    let wl_gets = db.metrics.whitelist_gets.load(Ordering::Relaxed);
    let wl_sets = db.metrics.whitelist_sets.load(Ordering::Relaxed);

    assert_eq!(list_chats, 0, "Expected zero full chats collection scans");
    assert!(
        um_gets <= 4,
        "Expected <= 4 user_mappings GETs across 44 msgs / 4 users, got {um_gets}"
    );
    assert!(
        um_sets <= 4,
        "Expected <= 4 user_mappings SETs across 44 msgs / 4 users, got {um_sets}"
    );
    assert!(
        wl_gets <= 1,
        "Expected whitelist cached (<=1 GET), got {wl_gets}"
    );
    assert_eq!(
        wl_sets, 0,
        "Expected zero redundant whitelist writes when group title unchanged"
    );
}

#[tokio::test]
async fn resilience_429_quota_recovery_without_cache_poisoning() {
    let dir = tempfile::tempdir().unwrap();
    let local_db = LocalJsonDb::open(dir.path().join("resilience_db.json")).unwrap();
    let db = Arc::new(InstrumentedDb::new(Arc::new(local_db)));

    let chat_id = -1002321279920_i64;
    db.inner
        .set_doc(
            "bot_settings/whitelist",
            json!({ "allowed_chats": { "-1002321279920": "Main Chat", "-100999": "Second Chat" } }),
            false,
        )
        .await
        .unwrap();
    db.inner
        .set_doc(
            "bot_settings/locked",
            json!({ "chats": [-100999] }),
            false,
        )
        .await
        .unwrap();
    db.inner
        .set_doc(
            "chats/-1002321279920/stats/777",
            json!({
                "full_name": "Tester",
                "week": 50,
                "all_time": 500,
                "join_date": 1700000000
            }),
            false,
        )
        .await
        .unwrap();

    // Turn ON 429 failures BEFORE creating AppState
    db.set_fail_429(true);
    let (_, state, _) =
        setup_test_bot("123456:RESILIENCE_TOKEN", Arc::clone(&db), false).await;

    let wl_during_429 = state.get_whitelist(false).await;
    assert!(wl_during_429.is_empty());
    assert!(
        !state.is_whitelist_loaded().await,
        "Whitelist must not mark itself loaded on DB 429 error"
    );
    assert!(
        !state.add_to_whitelist(-100555, "New").await,
        "add_to_whitelist must refuse to overwrite when initial load failed"
    );

    let locked_during_429 = get_locked_chats(&state).await;
    assert!(locked_during_429.is_empty());

    record_chat_message(&state, chat_id, 777, "Tester", false);
    record_chat_message(&state, chat_id, 777, "Tester", false);
    flush_stats_now(&state).await;
    let queued = state
        .chat_stats_batch
        .get(&(chat_id, 777))
        .expect("Stats delta must be re-queued when DB returns 429");
    assert_eq!(queued.week_inc, 2);
    assert_eq!(queued.all_time_inc, 2);
    drop(queued);

    // Simulate Firestore quota reset (no restart!)
    db.set_fail_429(false);

    let wl_recovered = state.get_whitelist(false).await;
    assert_eq!(
        wl_recovered.get(&chat_id).map(String::as_str),
        Some("Main Chat")
    );
    assert_eq!(
        wl_recovered.get(&-100999).map(String::as_str),
        Some("Second Chat")
    );
    assert!(state.is_whitelist_loaded().await);

    let locked_recovered = get_locked_chats(&state).await;
    assert_eq!(locked_recovered, vec![-100999]);

    flush_stats_now(&state).await;
    assert!(state.chat_stats_batch.is_empty());
    let stats_doc = db
        .inner
        .get_doc("chats/-1002321279920/stats/777")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stats_doc["week"], 52);
    assert_eq!(stats_doc["all_time"], 502);
    assert_eq!(stats_doc["join_date"], 1700000000);
}

#[tokio::test]
async fn e2e_prod_log_commands_and_admin_db_sc_callback() {
    let dir = tempfile::tempdir().unwrap();
    let local_db = LocalJsonDb::open(dir.path().join("prod_log_db.json")).unwrap();
    let db = Arc::new(InstrumentedDb::new(Arc::new(local_db)));

    let chat_id = -1002321279920_i64;
    let creator_id = 5416583030_i64;
    let mut allowed = serde_json::Map::new();
    allowed.insert("-1002321279920".into(), json!("Puxxzz chat"));
    for i in 1..=9 {
        allowed.insert(format!("-100100000{i}"), json!(format!("Extra Chat {i}")));
    }
    db.inner
        .set_doc(
            "bot_settings/whitelist",
            json!({ "allowed_chats": allowed }),
            false,
        )
        .await
        .unwrap();

    let (base_url, _, http) =
        setup_test_bot("123456:PROD_LOG_TOKEN", Arc::clone(&db), false).await;

    send_ui_msg(&http, &base_url, chat_id, 8747396652, "/bonus@KazikTaniBaniGame").await;
    wait_bot_contains(&http, &base_url, chat_id, "Забрать бонус").await;

    send_ui_msg(&http, &base_url, chat_id, 8636953373, "Престиж").await;
    wait_bot_contains(&http, &base_url, chat_id, "СИСТЕМА ПРЕСТИЖА").await;

    send_ui_msg(&http, &base_url, creator_id, creator_id, "/admin").await;
    let admin_msg = wait_bot_contains(&http, &base_url, creator_id, "Панель Создателя").await;
    let admin_mid = admin_msg["message_id"].as_i64().unwrap();

    click_ui_cb(&http, &base_url, creator_id, creator_id, admin_mid, "db_sc_1").await;
    wait_bot_contains(&http, &base_url, creator_id, "2/2").await;

    click_ui_cb(&http, &base_url, creator_id, creator_id, admin_mid, "db_sc_0").await;
    wait_bot_contains(&http, &base_url, creator_id, "1/2").await;
}

#[tokio::test]
async fn quota_caching_prevents_repeated_scans_and_429_stops_flush() {
    let dir = tempfile::tempdir().unwrap();
    let local_db = LocalJsonDb::open(dir.path().join("quota_cache_db.json")).unwrap();
    let db = Arc::new(InstrumentedDb::new(Arc::new(local_db)));

    let chat_id = -1002321279920_i64;
    db.inner
        .set_doc(
            "bot_settings/whitelist",
            json!({ "allowed_chats": { "-1002321279920": "Main Chat" } }),
            false,
        )
        .await
        .unwrap();
    db.inner
        .set_doc(
            "chats/-1002321279920/users/555",
            json!({
                "full_name": "Worker",
                "escort_count": 3,
                "balance": 1000
            }),
            false,
        )
        .await
        .unwrap();

    let (base_url, state, http) =
        setup_test_bot("123456:QUOTA_CACHE_TOKEN", Arc::clone(&db), false).await;

    // 1. Repeat "топ путан" 4 times -> only 1 query_top_desc and 0 full users list_collection
    for _ in 0..4 {
        send_ui_msg(&http, &base_url, chat_id, 555, "топ путан").await;
        wait_bot_contains(&http, &base_url, chat_id, "ТОП-10 ПУТАН ЧАТА").await;
    }
    assert_eq!(db.metrics.user_list_queries.load(Ordering::Relaxed), 0);
    assert_eq!(db.metrics.top_queries.load(Ordering::Relaxed), 1);

    // 2. Evict top_escort cache & simulate 429 -> friendly error without raw JSON leak
    state.cache.delete(&format!("top_escort_list_{chat_id}"));
    db.set_fail_429(true);
    send_ui_msg(&http, &base_url, chat_id, 555, "топ путан").await;
    wait_bot_contains(&http, &base_url, chat_id, "лимит запросов Firestore").await;
    db.set_fail_429(false);

    // 3. Multi-round flush_stats_now reuses chat_stats_cache -> only 1 initial stats GET
    for _ in 0..3 {
        record_chat_message(&state, chat_id, 555, "Worker", false);
        flush_stats_now(&state).await;
    }
    assert_eq!(
        db.metrics.stats_gets.load(Ordering::Relaxed),
        1,
        "Stats cache must eliminate repeated get_doc reads across flushes"
    );

    // 4. When 429 occurs, flush_user_data stops on the first failure instead of spamming all dirty users
    let _ = state.user_mgr.flush_user_data().await;
    for uid in 901_i64..=905 {
        state
            .user_mgr
            .set_in_cache(chat_id, uid, json!({ "balance": 100 }))
            .await;
        state.user_mgr.mark_dirty(chat_id, uid);
    }
    let sets_before = db.metrics.total_sets.load(Ordering::Relaxed);
    db.set_fail_429(true);
    let hit = state.user_mgr.flush_user_data().await;
    let sets_after = db.metrics.total_sets.load(Ordering::Relaxed);
    assert!(hit);
    assert_eq!(
        sets_after - sets_before,
        1,
        "Flush must abort immediately after first 429 instead of firing all dirty writes"
    );
    assert_eq!(state.user_mgr.dirty_len(), 5);
}
