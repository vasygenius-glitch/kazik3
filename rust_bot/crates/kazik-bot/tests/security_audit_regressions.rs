use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kazik_core::config::Config;
use kazik_core::dispatcher::Dispatcher;
use kazik_core::runtime::{RuntimeStatus, TaskSupervisor};
use kazik_core::state::AppState;
use kazik_core::utils::format_spaces;
use kazik_core::v2::security::parse_chat_token;
use kazik_db::cache::GlobalCache;
use kazik_db::user_manager::UserManager;
use kazik_db::{init_db, Database};
use kazik_tg::{BotClient, Update};
use pseudo_tg::{build_router, PseudoTgState};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::task::JoinSet;

const TEST_CREATOR_ID: i64 = 5_416_583_030;
const TEST_BOT_TOKEN: &str = "123456:TEST_SECURITY_AUDIT_TOKEN";

struct TestEnv {
    _tmp: TempDir,
    base_url: String,
    http: reqwest::Client,
    db: Arc<dyn Database>,
    user_mgr: Arc<UserManager>,
    #[allow(dead_code)]
    state: Arc<AppState>,
    dispatcher: Arc<Dispatcher>,
}

impl TestEnv {
    async fn new() -> Self {
        let tmp = tempfile::tempdir().expect("tempdir");
        let local_db_path = tmp.path().join("local_db.json");
        let local_db_str = local_db_path.to_string_lossy().to_string();

        let ptg_state = Arc::new(PseudoTgState::new(TEST_BOT_TOKEN));
        let router = build_router(Arc::clone(&ptg_state));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let base_url = format!("http://{addr}");

        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });

        let (bot, _me) = BotClient::connect_with_fallback(
            TEST_BOT_TOKEN,
            Some(&base_url),
            Duration::from_secs(10),
            Duration::from_secs(5),
            Duration::from_millis(200),
        )
        .await
        .expect("connect bot");
        let bot = Arc::new(bot);

        let db = init_db("local", &local_db_str, "", None).expect("init local db");
        let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
        let cache = Arc::new(GlobalCache::new(60.0, 2048));
        let supervisor = Arc::new(TaskSupervisor::new(1.0, 60.0));
        let runtime_status = Arc::new(RuntimeStatus::new(Arc::clone(&supervisor)));

        let mut creator_ids = HashSet::new();
        creator_ids.insert(TEST_CREATOR_ID);

        let config = Config {
            bot_token: TEST_BOT_TOKEN.to_string(),
            firebase_key_path: String::new(),
            firebase_json: None,
            db_backend: "local".to_string(),
            local_db_path: local_db_str,
            creator_username: "creator_test".to_string(),
            creator_id: TEST_CREATOR_ID,
            creator_ids,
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
            telegram_api_url: Some(base_url.clone()),
            drop_pending_updates: false,
            v2_webapp_url: Some("https://example.test".to_string()),
            v2_app_short_name: "kazik_v2".to_string(),
            v2_max_bet: 50_000_000,
            assets_root: "assets".to_string(),
            web_dir: "v2/web".to_string(),
            enable_admin_eval: false,
        };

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
                            poll_disp.handle_update(u).await;
                        }
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
                }
            }
        });

        Self {
            _tmp: tmp,
            base_url,
            http: reqwest::Client::new(),
            db,
            user_mgr,
            state,
            dispatcher,
        }
    }

    async fn send_msg(
        &self,
        chat_id: i64,
        user_id: i64,
        text: &str,
        reply_to: Option<i64>,
    ) -> Value {
        self.http
            .post(format!("{}/ui/send", self.base_url))
            .json(&json!({
                "chat_id": chat_id,
                "user_id": user_id,
                "text": text,
                "reply_to_message_id": reply_to
            }))
            .send()
            .await
            .expect("send ui msg")
            .json()
            .await
            .expect("ui send json")
    }

    async fn click_cb(&self, chat_id: i64, user_id: i64, message_id: i64, data: &str) {
        self.http
            .post(format!("{}/ui/callback", self.base_url))
            .json(&json!({
                "chat_id": chat_id,
                "user_id": user_id,
                "message_id": message_id,
                "data": data
            }))
            .send()
            .await
            .expect("send ui cb");
    }

    async fn ui_messages(&self, chat_id: i64) -> Vec<Value> {
        let st: Value = self
            .http
            .get(format!("{}/ui/state", self.base_url))
            .send()
            .await
            .expect("ui state")
            .json()
            .await
            .expect("ui state json");
        st["messages"][chat_id.to_string()]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    async fn wait_bot_contains(&self, chat_id: i64, needle: &str, after_len: usize) -> Value {
        for _ in 0..120 {
            let arr = self.ui_messages(chat_id).await;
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
        let dump = self.ui_messages(chat_id).await;
        panic!("Timed out waiting for bot message containing '{needle}' in chat {chat_id}. Messages: {dump:?}");
    }

    async fn wait_bot_count_at_least(&self, chat_id: i64, min_total_bot_msgs: usize) -> Value {
        for _ in 0..120 {
            let arr = self.ui_messages(chat_id).await;
            let bot_msgs: Vec<&Value> = arr
                .iter()
                .filter(|m| m["from"]["is_bot"].as_bool() == Some(true))
                .collect();
            if bot_msgs.len() >= min_total_bot_msgs {
                return (*bot_msgs.last().unwrap()).clone();
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        let dump = self.ui_messages(chat_id).await;
        panic!("Timed out waiting for >= {min_total_bot_msgs} bot messages in chat {chat_id}. Messages: {dump:?}");
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(1_760_000_000)
}

#[tokio::test]
async fn test_prestige_business_sell_clears_biz_levels() {
    let env = TestEnv::new().await;
    let chat_id = -100_101;
    let uid = 20_001;

    env.send_msg(chat_id, uid, "/start", None).await;
    let welcome = env.wait_bot_count_at_least(chat_id, 1).await;
    let bot_mid = welcome["message_id"].as_i64().unwrap();

    // Case 1: inventory sell callback (inv_sellcf_)
    {
        let lock = env.user_mgr.get_user_lock(chat_id, uid);
        let _g = lock.lock().await;
        let mut u = env
            .user_mgr
            .get_user_data_locked(chat_id, uid, Some("alice"), Some("Alice"))
            .await
            .unwrap();
        u["inventory"] = json!({ "prestige_mine": 1 });
        u["biz_levels"] = json!({ "prestige_mine": 2, "other_biz": 3 });
        env.user_mgr.set_in_cache(chat_id, uid, u).await;
        env.user_mgr.mark_dirty(chat_id, uid);
    }

    env.click_cb(chat_id, uid, bot_mid, &format!("inv_sellcf_prestige_mine_1_{uid}"))
        .await;
    for _ in 0..100 {
        let u_check = env.user_mgr.get_user_data(chat_id, uid, None, None).await.unwrap();
        if u_check["inventory"].get("prestige_mine").and_then(|v| v.as_i64()).unwrap_or(0) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    let u1 = env.user_mgr.get_user_data(chat_id, uid, None, None).await.unwrap();
    assert_eq!(
        u1["inventory"]
            .get("prestige_mine")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        0,
        "inventory sell must remove prestige_mine"
    );
    assert!(
        u1["biz_levels"].get("prestige_mine").is_none(),
        "inv_sellcf_ must remove prestige_mine from biz_levels, got: {:?}",
        u1["biz_levels"]
    );
    assert_eq!(u1["biz_levels"]["other_biz"].as_i64(), Some(3));

    // Case 2: shop sell callback (sell_confirm_)
    let before_prof = env.ui_messages(chat_id).await.len();
    env.send_msg(chat_id, uid, "/profile", None).await;
    let prof = env.wait_bot_contains(chat_id, "Профиль", before_prof).await;
    let bot_mid2 = prof["message_id"].as_i64().unwrap();

    {
        let lock = env.user_mgr.get_user_lock(chat_id, uid);
        let _g = lock.lock().await;
        let mut u = env
            .user_mgr
            .get_user_data_locked(chat_id, uid, None, None)
            .await
            .unwrap();
        u["inventory"] = json!({ "prestige_mine": 1 });
        u["biz_levels"] = json!({ "prestige_mine": 4 });
        env.user_mgr.set_in_cache(chat_id, uid, u).await;
        env.user_mgr.mark_dirty(chat_id, uid);
    }

    tokio::time::sleep(Duration::from_millis(900)).await;
    env.click_cb(
        chat_id,
        uid,
        bot_mid2,
        &format!("sell_confirm_prestige_mine_1_{uid}"),
    )
    .await;
    for _ in 0..100 {
        let u_check = env.user_mgr.get_user_data(chat_id, uid, None, None).await.unwrap();
        if u_check["inventory"].get("prestige_mine").and_then(|v| v.as_i64()).unwrap_or(0) == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    let u2 = env.user_mgr.get_user_data(chat_id, uid, None, None).await.unwrap();
    assert_eq!(
        u2["inventory"]
            .get("prestige_mine")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        0,
        "shop sell_confirm_ must remove prestige_mine"
    );
    assert!(
        u2["biz_levels"].get("prestige_mine").is_none(),
        "sell_confirm_ must remove prestige_mine from biz_levels, got: {:?}",
        u2["biz_levels"]
    );
}

#[tokio::test]
async fn test_overflow_max_bet_rejected() {
    let env = TestEnv::new().await;
    let chat_id = -100_102;
    let uid = 20_002;

    env.send_msg(chat_id, TEST_CREATOR_ID, "/set_season new_year_prep", None)
        .await;
    env.wait_bot_contains(chat_id, "new_year_prep", 0).await;

    env.send_msg(chat_id, uid, "/start", None).await;
    env.wait_bot_count_at_least(chat_id, 2).await;

    {
        let lock = env.user_mgr.get_user_lock(chat_id, uid);
        let _g = lock.lock().await;
        let mut u = env
            .user_mgr
            .get_user_data_locked(chat_id, uid, None, None)
            .await
            .unwrap();
        u["balance"] = json!(9_000_000_000_i64);
        env.user_mgr.set_in_cache(chat_id, uid, u).await;
        env.user_mgr.mark_dirty(chat_id, uid);
    }

    let huge = i64::MAX.to_string();

    for (cmd, expected_bot_delta) in [
        (format!("/dice {huge}"), 1usize),
        (format!("/slots {huge}"), 1),
        (format!("/roulette {huge} 7"), 1),
        (format!("/ny_spin {huge}"), 1),
    ] {
        let before = env.ui_messages(chat_id).await.len();
        env.send_msg(chat_id, uid, &cmd, None).await;
        let reply = env.wait_bot_contains(chat_id, "", before + expected_bot_delta - 1).await;
        let txt = reply["text"].as_str().unwrap_or("");
        assert!(
            !txt.contains("ПОДТВЕРЖДЕНИЕ СТАВКИ"),
            "Overflow bet for '{cmd}' must be rejected immediately, got: {txt}"
        );
    }

    let u = env.user_mgr.get_user_data(chat_id, uid, None, None).await.unwrap();
    assert_eq!(u["balance"].as_i64().unwrap(), 9_000_000_000_i64);
}

#[tokio::test]
async fn test_self_reply_debt_deal_will_no_deadlock() {
    let env = TestEnv::new().await;
    let chat_id = -100_103;
    let uid = 20_003;

    let seed = env.send_msg(chat_id, uid, "/start", None).await;
    let self_mid = seed["message"]["message_id"].as_i64().unwrap();
    env.wait_bot_count_at_least(chat_id, 1).await;

    for (cmd, needle) in [
        ("выплатить 100", "самому себе"),
        ("сделка 100 меч", "с самим собой"),
        ("наследство", "самому себе"),
    ] {
        let before = env.ui_messages(chat_id).await.len();
        env.send_msg(chat_id, uid, cmd, Some(self_mid)).await;
        let res = tokio::time::timeout(
            Duration::from_secs(5),
            env.wait_bot_contains(chat_id, needle, before),
        )
        .await;
        assert!(
            res.is_ok(),
            "Self-reply '{cmd}' timed out / deadlocked instead of rejecting cleanly"
        );
    }
}

#[tokio::test]
async fn test_open_auto_add_whitelist_preserves_entries_and_banchat_blocks_group() {
    let env = TestEnv::new().await;
    let existing_cid = -100_111_i64;
    let new_cid = -100_222_i64;
    let uid = 20_004_i64;

    env.db
        .set_doc(
            "bot_settings/whitelist",
            json!({
                "allowed_chats": {
                    "-100111": "Existing Chat"
                }
            }),
            false,
        )
        .await
        .unwrap();

    // Open auto-add on new group -100222 must allow interaction AND keep -100111.
    env.send_msg(new_cid, uid, "/start", None).await;
    env.wait_bot_count_at_least(new_cid, 1).await;

    let wl = env
        .db
        .get_doc("bot_settings/whitelist")
        .await
        .unwrap()
        .expect("whitelist doc");
    let map = wl["allowed_chats"].as_object().unwrap();
    assert!(
        map.contains_key(&existing_cid.to_string()),
        "Existing whitelist chat -100111 must be preserved: {map:?}"
    );
    assert!(
        map.contains_key(&new_cid.to_string()),
        "New group -100222 must be auto-added: {map:?}"
    );

    // Creator bans -100222 from PM.
    let before_pm = env.ui_messages(TEST_CREATOR_ID).await.len();
    env.send_msg(TEST_CREATOR_ID, TEST_CREATOR_ID, &format!("/banchat {new_cid}"), None)
        .await;
    env.wait_bot_contains(TEST_CREATOR_ID, "добавлена в бан-лист", before_pm)
        .await;

    // Normal user sends /profile in banned -100222 -> then sends /profile in non-banned -100111 as a fence.
    let banned_before_count = env
        .ui_messages(new_cid)
        .await
        .into_iter()
        .filter(|m| m["from"]["is_bot"].as_bool() == Some(true))
        .count();

    env.send_msg(new_cid, uid, "/profile", None).await;
    let before_fence = env.ui_messages(existing_cid).await.len();
    env.send_msg(existing_cid, uid, "/profile", None).await;
    env.wait_bot_contains(existing_cid, "Профиль", before_fence)
        .await;

    let banned_after_count = env
        .ui_messages(new_cid)
        .await
        .into_iter()
        .filter(|m| m["from"]["is_bot"].as_bool() == Some(true))
        .count();
    assert_eq!(
        banned_after_count, banned_before_count,
        "Bot must stay completely silent in banned chat {new_cid}"
    );

    // Creator unbans -100222 -> /profile works again.
    let before_pm2 = env.ui_messages(TEST_CREATOR_ID).await.len();
    env.send_msg(
        TEST_CREATOR_ID,
        TEST_CREATOR_ID,
        &format!("/unbanchat {new_cid}"),
        None,
    )
    .await;
    env.wait_bot_contains(TEST_CREATOR_ID, "разбанена", before_pm2)
        .await;

    let before_unban = env.ui_messages(new_cid).await.len();
    env.send_msg(new_cid, uid, "/profile", None).await;
    env.wait_bot_contains(new_cid, "Профиль", before_unban).await;
}

#[tokio::test]
async fn test_path_traversal_blocked_in_local_db_and_notes() {
    let env = TestEnv::new().await;

    assert!(env
        .db
        .set_doc("../escape/doc", json!({"x": 1}), false)
        .await
        .is_err());
    assert!(env.db.get_doc("chats/..\\evil/doc").await.is_err());
    assert!(env.db.get_doc("chats/%2e%2e/evil").await.is_err());
    assert!(env.db.list_collection("chats/../evil").await.is_err());

    let chat_id = -100_105;
    let before = env.ui_messages(chat_id).await.len();
    env.send_msg(chat_id, TEST_CREATOR_ID, "!заметка ../../evil payload", None)
        .await;
    env.wait_bot_contains(chat_id, "Использование:", before).await;

    let notes = env
        .db
        .list_collection(&format!("chats/{chat_id}/notes"))
        .await
        .unwrap_or_default();
    assert!(notes.is_empty(), "No note should be created for traversal name");
}

#[test]
fn test_parse_chat_token_unicode_and_invalid_safe() {
    assert_eq!(parse_chat_token(TEST_BOT_TOKEN, "привет-мир:abc"), None);
    assert_eq!(parse_chat_token(TEST_BOT_TOKEN, "яяяяяяяя"), None);
    assert_eq!(parse_chat_token(TEST_BOT_TOKEN, ""), None);
    assert_eq!(parse_chat_token(TEST_BOT_TOKEN, "invalid_ascii_without_colon"), None);
    assert_eq!(parse_chat_token(TEST_BOT_TOKEN, "-100123:deadbeef"), None);
}

#[tokio::test]
async fn test_steal_low_balance_and_format_spaces_i64_min() {
    assert_eq!(
        format_spaces(i64::MIN),
        "-9 223 372 036 854 775 808",
        "format_spaces(i64::MIN) must not panic on abs overflow"
    );

    let env = TestEnv::new().await;
    let chat_id = -100_107;
    let thief = 20_007_i64;
    let victim = 20_008_i64;

    env.send_msg(chat_id, thief, "/start", None).await;
    env.wait_bot_count_at_least(chat_id, 1).await;
    let victim_post = env.send_msg(chat_id, victim, "/start", None).await;
    let victim_mid = victim_post["message"]["message_id"].as_i64().unwrap();
    env.wait_bot_count_at_least(chat_id, 2).await;

    {
        let lock = env.user_mgr.get_user_lock(chat_id, victim);
        let _g = lock.lock().await;
        let mut v = env
            .user_mgr
            .get_user_data_locked(chat_id, victim, None, None)
            .await
            .unwrap();
        v["balance"] = json!(50_i64);
        env.user_mgr.set_in_cache(chat_id, victim, v).await;
        env.user_mgr.mark_dirty(chat_id, victim);
    }

    let before = env.ui_messages(chat_id).await.len();
    env.send_msg(chat_id, thief, "украсть", Some(victim_mid)).await;
    let reply = env.wait_bot_contains(chat_id, "", before).await;
    let text = reply["text"].as_str().unwrap_or("");
    assert!(!text.is_empty(), "Steal on 50-balance victim must respond cleanly without panic");
}

#[tokio::test]
async fn test_banya_craft_concurrent_callbacks_no_dupe() {
    let env = TestEnv::new().await;
    let chat_id = -100_108;
    let uid = 20_009_i64;

    env.send_msg(chat_id, uid, "/start", None).await;
    let welcome = env.wait_bot_count_at_least(chat_id, 1).await;
    let bot_mid = welcome["message_id"].as_i64().unwrap();

    {
        let lock = env.user_mgr.get_user_lock(chat_id, uid);
        let _g = lock.lock().await;
        let mut u = env
            .user_mgr
            .get_user_data_locked(chat_id, uid, Some("crafter"), Some("Crafter"))
            .await
            .unwrap();
        u["inventory"] = json!({ "dictor_common": 3 });
        env.user_mgr.set_in_cache(chat_id, uid, u).await;
        env.user_mgr.mark_dirty(chat_id, uid);
    }

    let mut join_set = JoinSet::new();
    for idx in 0..5 {
        let disp = Arc::clone(&env.dispatcher);
        let update: Update = serde_json::from_value(json!({
            "update_id": 90_000 + idx,
            "callback_query": {
                "id": format!("cb_craft_{idx}"),
                "from": {
                    "id": uid,
                    "is_bot": false,
                    "first_name": "Crafter",
                    "username": "crafter"
                },
                "message": {
                    "message_id": bot_mid,
                    "date": now_unix(),
                    "chat": {
                        "id": chat_id,
                        "type": "supergroup",
                        "title": "Craft Chat"
                    },
                    "text": "Крафт"
                },
                "chat_instance": "test_inst",
                "data": format!("banya_craft_do_dictor_common:1:{uid}")
            }
        }))
        .expect("deserialize callback update");
        join_set.spawn(async move {
            disp.handle_update(update).await;
        });
    }
    while let Some(res) = join_set.join_next().await {
        res.expect("craft task joined");
    }

    let _ = env.user_mgr.flush_user_data().await;
    let u = env.user_mgr.get_user_data(chat_id, uid, None, None).await.unwrap();
    let common_left = u["inventory"]
        .get("dictor_common")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let simple_crafted = u["inventory"]
        .get("dictor_simple")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    assert!(
        matches!((common_left, simple_crafted), (0, 1) | (1, 0)),
        "Concurrent banya craft must execute exactly once: expected (common_left=0, simple=1) on success or (common_left=1, simple=0) on 15% failure, got ({common_left}, {simple_crafted})"
    );
}

#[tokio::test]
async fn test_discard_user_cache_prevents_stale_overwrite_on_restore() {
    let env = TestEnv::new().await;
    let chat_id = -100_109;
    let uid = 20_010_i64;

    env.db
        .set_doc(
            &format!("chats/{chat_id}/users/{uid}"),
            json!({ "user_id": uid, "chat_id": chat_id, "balance": 1000 }),
            false,
        )
        .await
        .unwrap();

    // Load into RAM cache, mutate dirty balance to 999_999.
    {
        let lock = env.user_mgr.get_user_lock(chat_id, uid);
        let _g = lock.lock().await;
        let mut cached = env
            .user_mgr
            .get_user_data_locked(chat_id, uid, None, None)
            .await
            .unwrap();
        assert_eq!(cached["balance"].as_i64(), Some(1000));
        cached["balance"] = json!(999_999_i64);
        env.user_mgr.set_in_cache(chat_id, uid, cached).await;
        env.user_mgr.mark_dirty(chat_id, uid);
    }

    // Simulate restore writing directly to DB, then discarding dirty RAM cache.
    env.db
        .set_doc(
            &format!("chats/{chat_id}/users/{uid}"),
            json!({ "user_id": uid, "chat_id": chat_id, "balance": 500 }),
            false,
        )
        .await
        .unwrap();

    env.user_mgr.discard_user_cache().await;
    let _ = env.user_mgr.flush_user_data().await;

    let after = env.user_mgr.get_user_data(chat_id, uid, None, None).await.unwrap();
    assert_eq!(
        after["balance"].as_i64(),
        Some(500),
        "Dirty RAM cache must not overwrite restored DB document after discard_user_cache"
    );
}

#[tokio::test]
async fn test_pm_bank_withdraw_updates_group_bank_capital() {
    let env = TestEnv::new().await;
    let group_cid = -100_555_i64;
    let banker_id = 30_001_i64;
    let alice = 20_011_i64;
    let now = now_unix();

    env.db
        .set_doc(
            &format!("chats/{group_cid}/banks/{banker_id}"),
            json!({
                "banker_id": banker_id,
                "name": "ТестБанк",
                "capital": 20_000_i64,
                "deposit_rate": 1.0,
                "loan_rate": 10.0,
                "owner_id": banker_id
            }),
            false,
        )
        .await
        .unwrap();

    env.db
        .set_doc(
            &format!("chats/{group_cid}/users/{alice}"),
            json!({
                "user_id": alice,
                "chat_id": group_cid,
                "balance": 1_000_i64,
                "bank_deposit": 10_000_i64,
                "bank_name": banker_id.to_string(),
                "deposit_start_time": now,
                "last_daily_time": now,
                "primary_chat": group_cid
            }),
            false,
        )
        .await
        .unwrap();
    env.user_mgr.set_user_primary_chat_cached(alice, group_cid);

    let before_pm = env.ui_messages(alice).await.len();
    env.send_msg(alice, alice, "/bank withdraw 4000", None).await;
    env.wait_bot_contains(alice, "Снято 4000", before_pm).await;

    let alice_doc = env
        .db
        .get_doc(&format!("chats/{group_cid}/users/{alice}"))
        .await
        .unwrap()
        .expect("alice doc");
    assert_eq!(alice_doc["balance"].as_i64(), Some(5_000));
    assert_eq!(alice_doc["bank_deposit"].as_i64(), Some(6_000));

    let bank_doc = env
        .db
        .get_doc(&format!("chats/{group_cid}/banks/{banker_id}"))
        .await
        .unwrap()
        .expect("bank doc");
    assert_eq!(bank_doc["capital"].as_i64(), Some(16_000));
}
