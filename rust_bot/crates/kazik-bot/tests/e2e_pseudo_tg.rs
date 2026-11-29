use std::sync::Arc;
use std::time::Duration;

use kazik_core::runtime::{RuntimeStatus, TaskSupervisor};
use kazik_core::{AppState, Config, Dispatcher};
use kazik_db::{init_db, GlobalCache, UserManager};
use kazik_tg::BotClient;
use pseudo_tg::{build_router, PseudoTgState};
use serde_json::{json, Value};

#[tokio::test]
async fn e2e_pseudo_tg_bot_flows() {
    let token = "123456:E2E_TEST_TOKEN";
    let ptg_state = Arc::new(PseudoTgState::new(token));
    let ptg_router = build_router(Arc::clone(&ptg_state));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    tokio::spawn(async move {
        axum::serve(listener, ptg_router).await.unwrap();
    });

    let dir = tempfile::tempdir().unwrap();
    let local_db_path = dir.path().join("test_db.json");

    let mut config = Config::from_env().unwrap();
    config.bot_token = token.to_string();
    config.db_backend = "local".to_string();
    config.local_db_path = local_db_path.to_string_lossy().to_string();
    config.telegram_api_url = Some(base_url.clone());
    config.disable_whitelist = true;
    config.creator_id = 5416583030;
    config.creator_ids = [5416583030].into_iter().collect();

    let db = init_db("local", &config.local_db_path, "", None).unwrap();
    let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
    let cache = Arc::new(GlobalCache::new(60.0, 1024));
    let supervisor = Arc::new(TaskSupervisor::new(1.0, 60.0));
    let runtime_status = Arc::new(RuntimeStatus::new(Arc::clone(&supervisor)));

    let (bot, me) = BotClient::connect_with_fallback(
        token,
        Some(&base_url),
        Duration::from_secs(10),
        Duration::from_secs(5),
        Duration::from_secs(1),
    )
    .await
    .unwrap();
    assert_eq!(me.username.as_deref(), Some("kazik_rust_bot"));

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

    // Run polling loop in background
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

    let http = reqwest::Client::new();
    let chat_id = -1001234567890_i64;
    let alice = 100001_i64;
    let bob = 100002_i64;
    let creator = 5416583030_i64;

    async fn send_msg(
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

    async fn wait_bot_msg(
        http: &reqwest::Client,
        base: &str,
        chat_id: i64,
        needle: &str,
    ) -> Value {
        for _ in 0..80 {
            let st: Value = http
                .get(format!("{base}/ui/state"))
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            if let Some(arr) = st["messages"][chat_id.to_string()].as_array() {
                if let Some(found) = arr.iter().rev().find(|m| {
                    m["from"]["is_bot"].as_bool() == Some(true)
                        && m["text"].as_str().unwrap_or("").contains(needle)
                }) {
                    return found.clone();
                }
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        panic!("Timed out waiting for bot message containing: {needle}");
    }

    // 1. /start & /balance for Alice
    send_msg(&http, &base_url, chat_id, alice, "/start", None).await;
    wait_bot_msg(&http, &base_url, chat_id, "Твой стартовый баланс — <b>500</b>").await;

    send_msg(&http, &base_url, chat_id, alice, "/balance", None).await;
    wait_bot_msg(&http, &base_url, chat_id, "Твой баланс: <b>500</b> сыроежек").await;

    // 2. /bonus -> click claim_bonus_ -> check receipt
    send_msg(&http, &base_url, chat_id, alice, "/bonus", None).await;
    let bonus_msg = wait_bot_msg(&http, &base_url, chat_id, "забрать свой доход и бонус").await;
    let cb_data = bonus_msg["reply_markup"]["inline_keyboard"][0][0]["callback_data"]
        .as_str()
        .unwrap()
        .to_string();
    http.post(format!("{base_url}/ui/callback"))
        .json(&json!({
            "chat_id": chat_id,
            "user_id": alice,
            "message_id": bonus_msg["message_id"],
            "data": cb_data
        }))
        .send()
        .await
        .unwrap();
    wait_bot_msg(&http, &base_url, chat_id, "Квитанция о доходах").await;

    // 3. /work -> click correct button
    send_msg(&http, &base_url, chat_id, alice, "/work", None).await;
    let work_msg = wait_bot_msg(&http, &base_url, chat_id, "ПРЕМИЯ:").await;
    let work_btns = work_msg["reply_markup"]["inline_keyboard"][0]
        .as_array()
        .unwrap();
    let correct_cb = work_btns
        .iter()
        .find(|b| b["callback_data"].as_str().unwrap().ends_with("_1"))
        .unwrap()["callback_data"]
        .as_str()
        .unwrap()
        .to_string();
    http.post(format!("{base_url}/ui/callback"))
        .json(&json!({
            "chat_id": chat_id,
            "user_id": alice,
            "message_id": work_msg["message_id"],
            "data": correct_cb
        }))
        .send()
        .await
        .unwrap();
    wait_bot_msg(&http, &base_url, chat_id, "Успех!").await;

    // 4. Bob posts a message, Alice replies with /pay 100
    let bob_post = send_msg(&http, &base_url, chat_id, bob, "привет!", None).await;
    let bob_mid = bob_post["message"]["message_id"].as_i64().unwrap();
    send_msg(&http, &base_url, chat_id, alice, "/pay 100", Some(bob_mid)).await;
    wait_bot_msg(&http, &base_url, chat_id, "Успешный перевод!").await;

    let bob_data = user_mgr.get_user_data(chat_id, bob, None, None).await.unwrap();
    assert_eq!(bob_data["balance"].as_i64().unwrap(), 600);

    // 5. Creator activates backrooms season -> /profile reflects seasonal strings
    send_msg(&http, &base_url, chat_id, creator, "/set_season backrooms", None).await;
    wait_bot_msg(&http, &base_url, chat_id, "Сезон 'backrooms'").await;
    send_msg(&http, &base_url, chat_id, alice, "/profile", None).await;
    wait_bot_msg(&http, &base_url, chat_id, "Энергия (Баланс)").await;

    // 6. /dice 100 -> confirm
    send_msg(&http, &base_url, chat_id, alice, "/dice 100", None).await;
    let dice_conf = wait_bot_msg(&http, &base_url, chat_id, "ПОДТВЕРЖДЕНИЕ СТАВКИ").await;
    let dice_cb = dice_conf["reply_markup"]["inline_keyboard"][0][0]["callback_data"]
        .as_str()
        .unwrap()
        .to_string();
    http.post(format!("{base_url}/ui/callback"))
        .json(&json!({
            "chat_id": chat_id,
            "user_id": alice,
            "message_id": dice_conf["message_id"],
            "data": dice_cb
        }))
        .send()
        .await
        .unwrap();
    wait_bot_msg(&http, &base_url, chat_id, "Игра в кости").await;

    // 7. /v2 on + /v2
    send_msg(&http, &base_url, chat_id, creator, "/v2 on", None).await;
    wait_bot_msg(&http, &base_url, chat_id, "Казик V2 включён в этом чате").await;
    send_msg(&http, &base_url, chat_id, alice, "/v2", None).await;
    let v2_msg = wait_bot_msg(&http, &base_url, chat_id, "Казик V2").await;
    assert!(v2_msg["reply_markup"]["inline_keyboard"][0][0]["url"]
        .as_str()
        .unwrap()
        .contains("t.me/kazik_rust_bot"));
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
            if let Some(found) = arr.iter().rev().find(|m| {
                m["from"]["is_bot"].as_bool() == Some(true)
                    && m["text"].as_str().unwrap_or("").contains(needle)
            }) {
                return found.clone();
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("Timed out waiting for bot message containing: {needle}");
}

async fn wait_bot_any(
    http: &reqwest::Client,
    base: &str,
    chat_id: i64,
    needles: &[&str],
) -> Value {
    for _ in 0..120 {
        let st: Value = http
            .get(format!("{base}/ui/state"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(arr) = st["messages"][chat_id.to_string()].as_array() {
            if let Some(found) = arr.iter().rev().find(|m| {
                if m["from"]["is_bot"].as_bool() != Some(true) {
                    return false;
                }
                let txt = m["text"].as_str().unwrap_or("");
                needles.iter().any(|n| txt.contains(n))
            }) {
                return found.clone();
            }
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    panic!("Timed out waiting for bot message containing any of: {needles:?}");
}

fn find_cb_prefix(msg: &Value, prefix: &str) -> Option<String> {
    let rows = msg["reply_markup"]["inline_keyboard"].as_array()?;
    for row in rows {
        if let Some(cols) = row.as_array() {
            for btn in cols {
                if let Some(cb) = btn["callback_data"].as_str() {
                    if cb.starts_with(prefix) {
                        return Some(cb.to_string());
                    }
                }
            }
        }
    }
    None
}

#[tokio::test]
async fn e2e_stage2_economy_and_games() {
    let token = "123456:E2E_STAGE2_TOKEN";
    let ptg_state = Arc::new(PseudoTgState::new(token));
    let ptg_router = build_router(Arc::clone(&ptg_state));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    tokio::spawn(async move {
        axum::serve(listener, ptg_router).await.unwrap();
    });

    let dir = tempfile::tempdir().unwrap();
    let local_db_path = dir.path().join("test_stage2_db.json");

    let mut config = Config::from_env().unwrap();
    config.bot_token = token.to_string();
    config.db_backend = "local".to_string();
    config.local_db_path = local_db_path.to_string_lossy().to_string();
    config.telegram_api_url = Some(base_url.clone());
    config.disable_whitelist = true;
    config.creator_id = 5416583030;
    config.creator_ids = [5416583030].into_iter().collect();

    let db = init_db("local", &config.local_db_path, "", None).unwrap();
    let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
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
        Arc::clone(&db),
        Arc::clone(&user_mgr),
        Arc::clone(&cache),
        Arc::clone(&runtime_status),
    ));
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

    let http = reqwest::Client::new();
    let chat_id = -100999888777_i64;
    let alice = 200001_i64;
    let bob = 200002_i64;
    let charlie = 200003_i64;
    let creator = 5416583030_i64;

    // 1. /createpromo & /promo (valid, duplicate, limit reached)
    send_ui_msg(&http, &base_url, chat_id, creator, "/createpromo TEST2 600000 2", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Промокод <b>TEST2</b> успешно создан").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/promo TEST2", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "успешно активировали промокод <b>TEST2</b>").await;
    let alice_after_promo = user_mgr.get_user_data(chat_id, alice, None, None).await.unwrap();
    assert_eq!(alice_after_promo["balance"].as_i64().unwrap(), 600_500);

    send_ui_msg(&http, &base_url, chat_id, alice, "/promo TEST2", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Вы уже активировали этот промокод").await;

    send_ui_msg(&http, &base_url, chat_id, bob, "/promo TEST2", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "получили <b>600000</b> сыроежек").await;

    send_ui_msg(&http, &base_url, chat_id, charlie, "/promo TEST2", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "превышен лимит активаций").await;

    // 2. /shop buy flow
    send_ui_msg(&http, &base_url, chat_id, alice, "/shop", None).await;
    let shop_msg = wait_bot_contains(&http, &base_url, chat_id, "Выберите категорию").await;
    let shop_mid = shop_msg["message_id"].as_i64().unwrap();
    let biz_cat_cb = find_cb_prefix(&shop_msg, "shop_cat_biz_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, shop_mid, &biz_cat_cb).await;

    let cat_msg = wait_bot_contains(&http, &base_url, chat_id, "Категория:").await;
    let buy_cb = find_cb_prefix(&cat_msg, "buy_").unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    click_ui_cb(&http, &base_url, chat_id, alice, shop_mid, &buy_cb).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let alice_after_buy = user_mgr.get_user_data(chat_id, alice, None, None).await.unwrap();
    let inv_obj = alice_after_buy["inventory"].as_object().unwrap();
    assert!(inv_obj.values().any(|v| v.as_i64().unwrap_or(0) >= 1));

    // 3. /inv upgrade & sell flow
    send_ui_msg(&http, &base_url, chat_id, alice, "/inv", None).await;
    let inv_msg = wait_bot_contains(&http, &base_url, chat_id, "ВАШ ИНВЕНТАРЬ И КОЛЛЕКЦИЯ").await;
    let inv_mid = inv_msg["message_id"].as_i64().unwrap();
    let item_cb = find_cb_prefix(&inv_msg, "inv_item_").unwrap();
    let item_id = item_cb
        .strip_prefix("inv_item_")
        .unwrap()
        .rsplit_once('_')
        .unwrap()
        .0
        .to_string();
    tokio::time::sleep(Duration::from_millis(900)).await;
    click_ui_cb(&http, &base_url, chat_id, alice, inv_mid, &item_cb).await;

    let item_view = wait_bot_contains(&http, &base_url, chat_id, "<b>Уровень:</b> 1 / 5").await;
    let upg_cb = find_cb_prefix(&item_view, "inv_upg_").unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    click_ui_cb(&http, &base_url, chat_id, alice, inv_mid, &upg_cb).await;
    wait_bot_contains(&http, &base_url, chat_id, "<b>Уровень:</b> 2 / 5").await;

    let sell_cb = format!("inv_sell_{item_id}_{alice}");
    tokio::time::sleep(Duration::from_millis(900)).await;
    click_ui_cb(&http, &base_url, chat_id, alice, inv_mid, &sell_cb).await;
    let sell_menu = wait_bot_contains(&http, &base_url, chat_id, "Выберите количество для продажи:").await;
    let sell_cf = find_cb_prefix(&sell_menu, "inv_sellcf_").unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    click_ui_cb(&http, &base_url, chat_id, alice, inv_mid, &sell_cf).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let alice_after_sell = user_mgr.get_user_data(chat_id, alice, None, None).await.unwrap();
    assert_eq!(
        alice_after_sell["inventory"]
            .get(&item_id)
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        0
    );

    // 4. /skills
    send_ui_msg(&http, &base_url, chat_id, alice, "/skills", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Ваши навыки:").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/skills luck", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "🍀 Удача</b> до 1 уровня!").await;
    let alice_skills = user_mgr.get_user_data(chat_id, alice, None, None).await.unwrap();
    assert_eq!(alice_skills["skills"]["luck"].as_i64().unwrap(), 1);

    // 5. /pets, /buypet, /feed
    send_ui_msg(&http, &base_url, chat_id, alice, "/pets", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Зоомагазин Питомцев:").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/buypet hamster", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Вы успешно купили питомца").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/feed", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "еще не проголодался").await;

    // 6. /prestige locked -> unlocked -> confirmed with dictor preservation
    send_ui_msg(&http, &base_url, chat_id, alice, "/prestige", None).await;
    let p_locked_msg = wait_bot_contains(&http, &base_url, chat_id, "СИСТЕМА ПРЕСТИЖА").await;
    assert!(find_cb_prefix(&p_locked_msg, "prestige_locked_").is_some());

    user_mgr
        .update_user_field(chat_id, alice, "balance", json!(60_000_000))
        .await
        .unwrap();
    user_mgr
        .update_user_field(
            chat_id,
            alice,
            "inventory",
            json!({ "семечки": 3, "dictor_common": 1 }),
        )
        .await
        .unwrap();

    send_ui_msg(&http, &base_url, chat_id, alice, "/prestige", None).await;
    let p_ready_msg = wait_bot_contains(&http, &base_url, chat_id, "<b>3</b> / <b>3</b> шт. ✅")
        .await;
    let p_mid = p_ready_msg["message_id"].as_i64().unwrap();
    let p_ask_cb = find_cb_prefix(&p_ready_msg, "prestige_ask_1_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, p_mid, &p_ask_cb).await;

    let p_conf_msg = wait_bot_contains(&http, &base_url, chat_id, "ПОДТВЕРЖДЕНИЕ ПЕРЕРОЖДЕНИЯ").await;
    let p_conf_cb = find_cb_prefix(&p_conf_msg, "prestige_confirm_1_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, p_mid, &p_conf_cb).await;
    wait_bot_contains(&http, &base_url, chat_id, "ВЕЛИКОЕ ПЕРЕРОЖДЕНИЕ!").await;

    let alice_prest = user_mgr.get_user_data(chat_id, alice, None, None).await.unwrap();
    assert_eq!(alice_prest["prestige_level"].as_i64().unwrap(), 1);
    assert_eq!(alice_prest["balance"].as_i64().unwrap(), 10_000);
    assert_eq!(alice_prest["inventory"]["dictor_common"].as_i64().unwrap(), 1);
    assert!(alice_prest["inventory"].get("семечки").is_none());

    // 7. диктор & украсть
    send_ui_msg(&http, &base_url, chat_id, alice, "диктор", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Диктор говорит:").await;

    let bob_post = send_ui_msg(&http, &base_url, chat_id, bob, "привет, у меня есть бабки", None).await;
    let bob_mid = bob_post["message"]["message_id"].as_i64().unwrap();
    send_ui_msg(&http, &base_url, chat_id, alice, "украсть", Some(bob_mid)).await;
    wait_bot_any(
        &http,
        &base_url,
        chat_id,
        &["УСПЕШНАЯ КРАЖА!", "ПОЛИЦИЯ ПОЙМАЛА ВОРА!", "КРИТИЧЕСКИЙ ПРОВАЛ!"],
    )
    .await;

    // 8. /bj 100 -> confirm -> stand (or natural 21) + ai_memory check
    send_ui_msg(&http, &base_url, chat_id, alice, "/bj 100", None).await;
    let bj_conf = wait_bot_contains(&http, &base_url, chat_id, "BLACKJACK").await;
    let bj_conf_cb = find_cb_prefix(&bj_conf, "cas_conf_blackjack_").unwrap();
    click_ui_cb(
        &http,
        &base_url,
        chat_id,
        alice,
        bj_conf["message_id"].as_i64().unwrap(),
        &bj_conf_cb,
    )
    .await;
    let bj_board = wait_bot_any(
        &http,
        &base_url,
        chat_id,
        &["Рука крупье (?)", "Натуральный 21!"],
    )
    .await;
    if let Some(stand_cb) = find_cb_prefix(&bj_board, "bj_stand_") {
        let bj_mid = bj_board["message_id"].as_i64().unwrap();
        click_ui_cb(&http, &base_url, chat_id, alice, bj_mid, &stand_cb).await;
        wait_bot_any(
            &http,
            &base_url,
            chat_id,
            &["ПОБЕДА!", "НИЧЬЯ!", "КРУПЬЕ ПОБЕДИЛ."],
        )
        .await;
        let alice_ai = user_mgr.get_user_data(chat_id, alice, None, None).await.unwrap();
        assert_eq!(alice_ai["ai_memory"]["v"].as_i64().unwrap(), 3);
        assert!(alice_ai["ai_memory"]["g"]["blackjack"].is_object());
    }

    // 9. /baccarat 100
    send_ui_msg(&http, &base_url, chat_id, alice, "/baccarat 100", None).await;
    let bac_conf = wait_bot_contains(&http, &base_url, chat_id, "BACCARAT").await;
    let bac_cb = find_cb_prefix(&bac_conf, "cas_conf_baccarat_").unwrap();
    click_ui_cb(
        &http,
        &base_url,
        chat_id,
        alice,
        bac_conf["message_id"].as_i64().unwrap(),
        &bac_cb,
    )
    .await;
    wait_bot_contains(&http, &base_url, chat_id, "БАККАРА").await;

    // 10. /craps 100
    send_ui_msg(&http, &base_url, chat_id, alice, "/craps 100", None).await;
    let craps_conf = wait_bot_contains(&http, &base_url, chat_id, "CRAPS").await;
    let craps_cb = find_cb_prefix(&craps_conf, "cas_conf_craps_").unwrap();
    click_ui_cb(
        &http,
        &base_url,
        chat_id,
        alice,
        craps_conf["message_id"].as_i64().unwrap(),
        &craps_cb,
    )
    .await;
    wait_bot_contains(&http, &base_url, chat_id, "КРАПС").await;
}

#[tokio::test]
async fn e2e_stage3_banks_social_seasons() {
    std::env::set_var("KAZIK_FAST_ANIM", "1");
    std::env::set_var("KAZIK_TTS_OFFLINE", "1");

    let token = "123456:E2E_STAGE3_TOKEN";
    let ptg_state = Arc::new(PseudoTgState::new(token));
    let ptg_router = build_router(Arc::clone(&ptg_state));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    tokio::spawn(async move {
        axum::serve(listener, ptg_router).await.unwrap();
    });

    let dir = tempfile::tempdir().unwrap();
    let local_db_path = dir.path().join("test_stage3_db.json");

    let mut config = Config::from_env().unwrap();
    config.bot_token = token.to_string();
    config.db_backend = "local".to_string();
    config.local_db_path = local_db_path.to_string_lossy().to_string();
    config.telegram_api_url = Some(base_url.clone());
    config.disable_whitelist = true;
    config.creator_id = 5416583030;
    config.creator_ids = [5416583030].into_iter().collect();

    let db = init_db("local", &config.local_db_path, "", None).unwrap();
    let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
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
        Arc::clone(&db),
        Arc::clone(&user_mgr),
        Arc::clone(&cache),
        Arc::clone(&runtime_status),
    ));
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

    let http = reqwest::Client::new();
    let chat_id = -100777666555_i64;
    let alice = 300001_i64;
    let bob = 300002_i64;
    let creator = 5416583030_i64;
    let shabby_id = 6896326008_i64;

    // Seed balances & banker role
    user_mgr.update_user_field(chat_id, alice, "is_banker", json!(true)).await.unwrap();
    user_mgr.update_user_field(chat_id, alice, "balance", json!(5_000_000)).await.unwrap();
    user_mgr.update_user_field(chat_id, bob, "balance", json!(5_000_000)).await.unwrap();
    user_mgr.update_user_field(chat_id, bob, "inventory", json!({ "семечки": 2, "condom": 2 })).await.unwrap();
    user_mgr.update_user_field(chat_id, creator, "balance", json!(50_000_000)).await.unwrap();

    // 1. Banks: create, list, deposit, withdraw, stats, upgrades, forge, lobby, incass, audit, lobby blacklist
    send_ui_msg(&http, &base_url, chat_id, alice, "создать банк СберКрот", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Банк успешно создан!").await;

    send_ui_msg(&http, &base_url, chat_id, bob, "/bank list", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "СберКрот").await;

    send_ui_msg(&http, &base_url, chat_id, bob, "/bank deposit 500000 СберКрот", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Депозит пополнен на 500000 сыр.").await;

    send_ui_msg(&http, &base_url, chat_id, bob, "/bank withdraw 100000", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Снято 100000 сыроежек со счета.").await;

    // Fund bank for upgrades & lobbying
    db.set_doc(&format!("chats/{chat_id}/banks/{alice}"), json!({ "capital": 30_000_000 }), true)
        .await
        .unwrap();
    kazik_core::handlers::bank::invalidate_bank_cache(&state, chat_id, Some(alice), Some("СберКрот"));

    send_ui_msg(&http, &base_url, chat_id, alice, "/bank_stats", None).await;
    let bstat_msg = wait_bot_contains(&http, &base_url, chat_id, "Панель управления банком").await;
    let bstat_mid = bstat_msg["message_id"].as_i64().unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, bstat_mid, &format!("bstat_upgrades_{alice}")).await;
    wait_bot_contains(&http, &base_url, chat_id, "Улучшения банка").await;
    click_ui_cb(&http, &base_url, chat_id, alice, bstat_mid, &format!("bstat_buyupg_armor_{alice}")).await;
    wait_bot_contains(&http, &base_url, chat_id, "Ур. 1/5").await;
    click_ui_cb(&http, &base_url, chat_id, alice, bstat_mid, &format!("bstat_forge_{alice}")).await;
    wait_bot_contains(&http, &base_url, chat_id, "Теневые и политические схемы").await;
    click_ui_cb(&http, &base_url, chat_id, alice, bstat_mid, &format!("bstat_actlobby_tax_{alice}")).await;
    wait_bot_contains(&http, &base_url, chat_id, "Налоговый Рай").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/incass", None).await;
    let inc_msg = wait_bot_contains(&http, &base_url, chat_id, "Рейс инкассаторов начат").await;
    click_ui_cb(
        &http,
        &base_url,
        chat_id,
        alice,
        inc_msg["message_id"].as_i64().unwrap(),
        &format!("incass_cashout_{alice}"),
    )
    .await;
    wait_bot_contains(&http, &base_url, chat_id, "Машина благополучно вернулась").await;

    let bob_post = send_ui_msg(&http, &base_url, chat_id, bob, "аудит тест", None).await;
    let bob_mid = bob_post["message"]["message_id"].as_i64().unwrap();
    send_ui_msg(&http, &base_url, chat_id, alice, "аудит", Some(bob_mid)).await;
    wait_bot_any(&http, &base_url, chat_id, &["ТЕНЕВОЙ АУДИТ ЗАВЕРШЕН", "АУДИТ ПРОВАЛЕН"]).await;

    send_ui_msg(&http, &base_url, chat_id, alice, &format!("лобби бан {bob}"), None).await;
    wait_bot_contains(&http, &base_url, chat_id, "добавлен в черный список лоббирования").await;
    send_ui_msg(&http, &base_url, chat_id, alice, &format!("лобби разбан {bob}"), None).await;
    wait_bot_contains(&http, &base_url, chat_id, "удален из черного списка лоббирования").await;

    // Shabby Wadiya bank
    user_mgr.update_user_field(chat_id, shabby_id, "is_banker", json!(true)).await.unwrap();
    db.set_doc(
        &format!("chats/{chat_id}/banks/{shabby_id}"),
        json!({ "name": "Вадия Ойл", "capital": 2_000_000, "banker_name": "Аладин", "deposit_rate": 13.0 }),
        false,
    )
    .await
    .unwrap();
    send_ui_msg(&http, &base_url, chat_id, shabby_id, "/bank_stats", None).await;
    let wadiya_msg = wait_bot_contains(&http, &base_url, chat_id, "Aladeen Oil Tower").await;
    let w_mid = wadiya_msg["message_id"].as_i64().unwrap();
    click_ui_cb(&http, &base_url, chat_id, shabby_id, w_mid, &format!("bshabby_aladeen_{shabby_id}")).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let w_doc = db.get_doc(&format!("chats/{chat_id}/banks/{shabby_id}")).await.unwrap().unwrap();
    assert!(w_doc["last_aladeen_time"].as_i64().unwrap_or(0) > 0);

    // 2. Loans: credit -> bk_yes -> мои долги -> выплатить -> калькулятор
    let alice_post = send_ui_msg(&http, &base_url, chat_id, alice, "я банкир", None).await;
    let alice_mid = alice_post["message"]["message_id"].as_i64().unwrap();
    send_ui_msg(&http, &base_url, chat_id, alice, "кредит 1000 20 7", Some(bob_mid)).await;
    let loan_msg = wait_bot_contains(&http, &base_url, chat_id, "Кредитный договор с банком").await;
    let bk_yes = find_cb_prefix(&loan_msg, "bk_yes_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, loan_msg["message_id"].as_i64().unwrap(), &bk_yes).await;
    wait_bot_contains(&http, &base_url, chat_id, "Кредит оформлен на <b>7</b> дн.").await;

    send_ui_msg(&http, &base_url, chat_id, bob, "мои долги", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Твои долги:").await;

    send_ui_msg(&http, &base_url, chat_id, bob, "выплатить 1200", Some(alice_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "Долг полностью закрыт").await;
    let bob_score_data = user_mgr.get_user_data(chat_id, bob, None, None).await.unwrap();
    assert_eq!(bob_score_data["credit_score"].as_i64().unwrap(), 110);

    send_ui_msg(&http, &base_url, chat_id, bob, "калькулятор 10000 10 7", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Расчёт кредита").await;

    // 3. Contracts: договор, сделка, наследство
    send_ui_msg(&http, &base_url, chat_id, alice, "договор отдать сыр", Some(bob_mid)).await;
    let con_msg = wait_bot_contains(&http, &base_url, chat_id, "ОФИЦИАЛЬНЫЙ ДОГОВОР").await;
    let con_yes = find_cb_prefix(&con_msg, "deal_yes_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, con_msg["message_id"].as_i64().unwrap(), &con_yes).await;
    wait_bot_contains(&http, &base_url, chat_id, "Договор подписан обеими сторонами").await;

    send_ui_msg(&http, &base_url, chat_id, bob, "сделка 5000 семечки", Some(alice_mid)).await;
    let tr_msg = wait_bot_contains(&http, &base_url, chat_id, "КУПЛЯ-ПРОДАЖА").await;
    let tr_yes = find_cb_prefix(&tr_msg, "deal_yes_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, tr_msg["message_id"].as_i64().unwrap(), &tr_yes).await;
    wait_bot_contains(&http, &base_url, chat_id, "Сделка завершена!").await;

    let testator = 300009_i64;
    user_mgr.update_user_field(chat_id, testator, "balance", json!(7777)).await.unwrap();
    let test_post = send_ui_msg(&http, &base_url, chat_id, alice, "жду наследство", None).await;
    send_ui_msg(
        &http,
        &base_url,
        chat_id,
        testator,
        "наследство",
        Some(test_post["message"]["message_id"].as_i64().unwrap()),
    )
    .await;
    let will_msg = wait_bot_contains(&http, &base_url, chat_id, "ПЕРЕДАЧА НАСЛЕДСТВА").await;
    let will_yes = find_cb_prefix(&will_msg, "deal_yes_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, will_msg["message_id"].as_i64().unwrap(), &will_yes).await;
    wait_bot_contains(&http, &base_url, chat_id, "Наследство принято!").await;

    // 4. Escort: нанять -> esc_yes -> топ путан
    send_ui_msg(&http, &base_url, chat_id, alice, "нанять 2000", Some(bob_mid)).await;
    let esc_msg = wait_bot_contains(&http, &base_url, chat_id, "Заказ интим-услуг!").await;
    let esc_yes = find_cb_prefix(&esc_msg, "esc_yes_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, esc_msg["message_id"].as_i64().unwrap(), &esc_yes).await;
    wait_bot_contains(&http, &base_url, chat_id, "ЖЕСТКИЙ ИНТИМ!").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "топ путан", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ТОП-10 ПУТАН ЧАТА").await;

    // 5. Marriage + Gift + Divorce + RP + Karma + Tactical Duel + Clans
    send_ui_msg(&http, &base_url, chat_id, alice, "брак", Some(bob_mid)).await;
    let m_msg = wait_bot_contains(&http, &base_url, chat_id, "Предложение руки и сердца").await;
    let m_mid = m_msg["message_id"].as_i64().unwrap();
    send_ui_msg(&http, &base_url, chat_id, creator, "подарок 10000", Some(m_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "вложил <b>10000</b> сыроежек в свадебный бюджет").await;
    let m_yes = find_cb_prefix(&m_msg, "marry_yes_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, m_mid, &m_yes).await;
    wait_bot_contains(&http, &base_url, chat_id, "СВАДЬБА!").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "развод", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "успешно расторгли брак").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "обнять", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "нежно обнял(а)").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "+", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "повышено!").await;

    send_ui_msg(&http, &base_url, chat_id, creator, "дуэль 100", Some(bob_mid)).await;
    let d_inv = wait_bot_contains(&http, &base_url, chat_id, "бросает вызов").await;
    let d_mid = d_inv["message_id"].as_i64().unwrap();
    let d_yes = find_cb_prefix(&d_inv, "duelinv_yes_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, d_mid, &d_yes).await;
    let d_board = wait_bot_contains(&http, &base_url, chat_id, "КРОВАВАЯ ДУЭЛЬ").await;
    let shoot_cb = find_cb_prefix(&d_board, "tduel_").unwrap().replace("_aim", "_shoot");
    click_ui_cb(&http, &base_url, chat_id, creator, d_mid, &shoot_cb).await;
    wait_bot_contains(&http, &base_url, chat_id, "СМЕРТЕЛЬНЫЙ ВЫСТРЕЛ").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/clan create Альфа", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "успешно создан").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/clan invite", Some(bob_mid)).await;
    let ci_msg = wait_bot_contains(&http, &base_url, chat_id, "Приглашение в клан").await;
    let ci_yes = find_cb_prefix(&ci_msg, "claninv_yes_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, ci_msg["message_id"].as_i64().unwrap(), &ci_yes).await;
    wait_bot_contains(&http, &base_url, chat_id, "успешно вступил(а) в клан").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/clan deposit 10000", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "пожертвовали <b>10000</b>").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/clan withdraw 2000", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Вы сняли <b>2000</b> из казны").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/clan rename Омега", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "переименован").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/clan disband", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "был распущен Лидером").await;

    // 6. Seasonal events across all 5 active season suites
    send_ui_msg(&http, &base_url, chat_id, creator, "/set_season summer", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Сезон 'summer'").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/beach_spin 100", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ПЛЯЖНЫЙ СПИН").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/summer_case", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ОТКРЫТИЕ ЛЕТНЕГО КЕЙСА").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/resort_invest 5000", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ИНВЕСТИЦИИ В КУРОРТЫ").await;

    send_ui_msg(&http, &base_url, chat_id, creator, "/set_season cozy_autumn", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Сезон 'cozy_autumn'").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/autumn_spin 100", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ОСЕННИЙ СПИН").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/cozy_case", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ОТКРЫТИЕ ОСЕННЕГО КЕЙСА").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/tea", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "УЮТНОЕ ЧАЕПИТИЕ").await;

    send_ui_msg(&http, &base_url, chat_id, creator, "/set_season analog_horror", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Сезон 'analog_horror'").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/vhs_spin 100", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "АНАЛОГОВЫЙ ТЕЛЕСПИН").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/vhs_case 1", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ОТКРЫТИЕ АНАЛОГОВЫХ КЕЙСОВ").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/tape", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ПРОСМОТР АНАЛОГОВОЙ ЗАПИСИ").await;

    send_ui_msg(&http, &base_url, chat_id, creator, "/set_season tayniy_baniy", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Сезон 'tayniy_baniy'").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/banya_case 1", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ОТКРЫТИЕ БАННЫХ КЕЙСОВ").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/banya_spin 100", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "БАННЫЙ СПИН").await;
    user_mgr.update_user_field(chat_id, bob, "inventory", json!({ "dictor_common": 3 })).await.unwrap();
    send_ui_msg(&http, &base_url, chat_id, creator, &format!("/give_dictor {alice} rare"), None).await;
    wait_bot_contains(&http, &base_url, chat_id, "успешно выдан пользователю").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/banya_dictor", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "черный кролик").await;
    send_ui_msg(&http, &base_url, chat_id, bob, "/banya_craft", None).await;
    let bc_msg = wait_bot_contains(&http, &base_url, chat_id, "АПГРЕЙДЕР ДИКТОРОВ").await;
    let bc_sel = find_cb_prefix(&bc_msg, "banya_craft_sel_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, bc_msg["message_id"].as_i64().unwrap(), &bc_sel).await;
    let bc_do_msg = wait_bot_contains(&http, &base_url, chat_id, "НАСТРОЙКА АПГРЕЙДА").await;
    let bc_do = find_cb_prefix(&bc_do_msg, "banya_craft_do_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, bc_do_msg["message_id"].as_i64().unwrap(), &bc_do).await;
    wait_bot_contains(&http, &base_url, chat_id, "РЕЗУЛЬТАТЫ МАССОВОГО АПГРЕЙДА").await;

    send_ui_msg(&http, &base_url, chat_id, creator, "/set_season new_year_prep", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Сезон 'new_year_prep'").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/ny_spin 100", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "НОВОГОДНИЙ СПИН").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/ny_case", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ОТКРЫТИЕ НОВОГОДНЕГО ПОДАРКА").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/mandarin", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "НОВОГОДНИЙ ПЕРЕКУС").await;
}

#[tokio::test]
async fn e2e_stage4_advanced_casino_and_pvp() {
    let token = "123456:E2E_STAGE4_TOKEN";
    let ptg_state = Arc::new(PseudoTgState::new(token));
    let ptg_router = build_router(Arc::clone(&ptg_state));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    tokio::spawn(async move {
        axum::serve(listener, ptg_router).await.unwrap();
    });

    let dir = tempfile::tempdir().unwrap();
    let local_db_path = dir.path().join("test_db_s4.json");

    let mut config = Config::from_env().unwrap();
    config.bot_token = token.to_string();
    config.db_backend = "local".to_string();
    config.local_db_path = local_db_path.to_string_lossy().to_string();
    config.telegram_api_url = Some(base_url.clone());
    config.disable_whitelist = true;
    config.creator_id = 5416583030;
    config.creator_ids = [5416583030].into_iter().collect();

    let db = init_db("local", &config.local_db_path, "", None).unwrap();
    let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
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
        Arc::clone(&db),
        Arc::clone(&user_mgr),
        Arc::clone(&cache),
        Arc::clone(&runtime_status),
    ));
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

    let http = reqwest::Client::new();
    let chat_id = -100888999000_i64;
    let alice = 400001_i64;
    let bob = 400002_i64;
    let creator = 5416583030_i64;

    user_mgr.update_user_field(chat_id, alice, "balance", json!(1_000_000)).await.unwrap();
    user_mgr.update_user_field(chat_id, bob, "balance", json!(1_000_000)).await.unwrap();
    user_mgr.update_user_field(chat_id, creator, "balance", json!(10_000_000)).await.unwrap();

    // 1. RPS
    send_ui_msg(&http, &base_url, chat_id, alice, "/rps 100", None).await;
    let rps_conf = wait_bot_contains(&http, &base_url, chat_id, "ПОДТВЕРЖДЕНИЕ СТАВКИ").await;
    let rps_conf_cb = find_cb_prefix(&rps_conf, "cas_conf_rps_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, rps_conf["message_id"].as_i64().unwrap(), &rps_conf_cb).await;
    let rps_menu = wait_bot_contains(&http, &base_url, chat_id, "Камень-Ножницы-Бумага против ИИ").await;
    let rps_play_cb = find_cb_prefix(&rps_menu, "rpsP:").unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, rps_menu["message_id"].as_i64().unwrap(), &rps_play_cb).await;
    wait_bot_contains(&http, &base_url, chat_id, "Анализ вашего стиля ИИ").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/rps_stats", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ИИ-Анализ:").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/rps_reset", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Память ИИ успешно сброшена").await;

    // 2. Cups (Creator wins guaranteed)
    send_ui_msg(&http, &base_url, chat_id, creator, "/cups 100", None).await;
    let cups_menu = wait_bot_contains(&http, &base_url, chat_id, "Игра в наперстки").await;
    let cups_diff = find_cb_prefix(&cups_menu, "cups_diff|100|easy").unwrap();
    click_ui_cb(&http, &base_url, chat_id, creator, cups_menu["message_id"].as_i64().unwrap(), &cups_diff).await;
    let cups_conf = wait_bot_contains(&http, &base_url, chat_id, "CUPS_EASY").await;
    let cups_conf_cb = find_cb_prefix(&cups_conf, "cas_conf_cups_easy_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, creator, cups_conf["message_id"].as_i64().unwrap(), &cups_conf_cb).await;
    let cups_ready = wait_bot_contains(&http, &base_url, chat_id, "Выбирайте наперсток!").await;
    let cups_pick = find_cb_prefix(&cups_ready, "cups|").unwrap();
    click_ui_cb(&http, &base_url, chat_id, creator, cups_ready["message_id"].as_i64().unwrap(), &cups_pick).await;
    wait_bot_contains(&http, &base_url, chat_id, "ПОБЕДА!").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "/cups_stats", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Статистика наперстков").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "/cups_top", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Топ игроков в наперстки").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "/cups_help", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Как играть в наперстки").await;

    // 3. Jackpot
    send_ui_msg(&http, &base_url, chat_id, alice, "/jackpot 1000", None).await;
    let jp_lobby = wait_bot_contains(&http, &base_url, chat_id, "ДЖЕКПОТ (ОБЩИЙ БАНК)").await;
    let jp_mid = jp_lobby["message_id"].as_i64().unwrap();
    let jp_bet = find_cb_prefix(&jp_lobby, "jp_bet_").unwrap();
    let jp_roll = find_cb_prefix(&jp_lobby, "jp_roll_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, jp_mid, &jp_bet).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    click_ui_cb(&http, &base_url, chat_id, bob, jp_mid, &jp_bet).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    click_ui_cb(&http, &base_url, chat_id, alice, jp_mid, &jp_roll).await;
    wait_bot_contains(&http, &base_url, chat_id, "ДЖЕКПОТ СОРВАН!").await;

    // 4. Dice Duels (/duel accept + decline)
    let bob_post = send_ui_msg(&http, &base_url, chat_id, bob, "привет", None).await;
    let bob_mid = bob_post["message"]["message_id"].as_i64().unwrap();

    send_ui_msg(&http, &base_url, chat_id, alice, "/duel 100", Some(bob_mid)).await;
    let duel_inv = wait_bot_contains(&http, &base_url, chat_id, "ДУЭЛЬНЫЙ ВЫЗОВ!").await;
    let d_acc = find_cb_prefix(&duel_inv, "duel_accept:").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, duel_inv["message_id"].as_i64().unwrap(), &d_acc).await;
    wait_bot_contains(&http, &base_url, chat_id, "ИТОГ ДУЭЛИ").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/duel 100", Some(bob_mid)).await;
    let duel_inv2 = wait_bot_contains(&http, &base_url, chat_id, "Вызов действителен:").await;
    let d_dec = find_cb_prefix(&duel_inv2, "duel_decline:").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, duel_inv2["message_id"].as_i64().unwrap(), &d_dec).await;
    wait_bot_contains(&http, &base_url, chat_id, "отклонил дуэль").await;

    // 5. Video Poker
    send_ui_msg(&http, &base_url, chat_id, creator, "/poker", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "КАК ИГРАТЬ В ВИДЕОПОКЕР").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "/poker 100", None).await;
    let pk_conf = wait_bot_contains(&http, &base_url, chat_id, "Игра: <b>POKER</b>").await;
    let pk_conf_cb = find_cb_prefix(&pk_conf, "cas_conf_poker_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, creator, pk_conf["message_id"].as_i64().unwrap(), &pk_conf_cb).await;
    let pk_hand = wait_bot_contains(&http, &base_url, chat_id, "Jacks or Better").await;
    let pk_mid = pk_hand["message_id"].as_i64().unwrap();
    let pk_hold = find_cb_prefix(&pk_hand, "poker_hold_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, creator, pk_mid, &pk_hold).await;
    wait_bot_contains(&http, &base_url, chat_id, "Удержано: <b>1/5</b>").await;
    let pk_hint = find_cb_prefix(&pk_hand, "poker_hint_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, creator, pk_mid, &pk_hint).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    let pk_draw = find_cb_prefix(&pk_hand, "poker_draw_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, creator, pk_mid, &pk_draw).await;
    wait_bot_contains(&http, &base_url, chat_id, "Финал партии").await;

    // 6. Crash + Chart PNG
    send_ui_msg(&http, &base_url, chat_id, alice, "/crash 100", None).await;
    let cr_pre = wait_bot_contains(&http, &base_url, chat_id, "Подготовка к полету").await;
    let cr_mid = cr_pre["message_id"].as_i64().unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, cr_mid, "crash_theme_menu_100").await;
    wait_bot_contains(&http, &base_url, chat_id, "Выбери визуальную тему").await;
    click_ui_cb(&http, &base_url, chat_id, alice, cr_mid, "crash_theme_set_cyberpunk_100").await;
    wait_bot_contains(&http, &base_url, chat_id, "Cyberpunk").await;
    click_ui_cb(&http, &base_url, chat_id, alice, cr_mid, "crash_auto_menu_100").await;
    wait_bot_contains(&http, &base_url, chat_id, "автоматически обналичит ставку").await;
    click_ui_cb(&http, &base_url, chat_id, alice, cr_mid, "crash_auto_set_1.5_100").await;
    wait_bot_contains(&http, &base_url, chat_id, "1.50").await;
    click_ui_cb(&http, &base_url, chat_id, alice, cr_mid, "cas_conf_crash_100").await;

    // Wait for photo message AND final finish (ОБНАЛИЧЕНО or КРАШ)
    let mut saw_photo = false;
    let mut saw_finish = false;
    for _ in 0..80 {
        let st: Value = http
            .get(format!("{base_url}/ui/state"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(msgs) = st["messages"][chat_id.to_string()].as_array() {
            for m in msgs {
                if m["from"]["is_bot"].as_bool() == Some(true) {
                    if m["media_type"].as_str() == Some("photo") {
                        saw_photo = true;
                    }
                    let txt = m["text"].as_str().unwrap_or("");
                    if txt.contains("ОБНАЛИЧЕНО") || txt.contains("КРАШ ·") {
                        saw_finish = true;
                    }
                }
            }
        }
        if saw_photo && saw_finish {
            break;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    assert!(saw_photo, "Expected Crash PNG photo message");
    assert!(saw_finish, "Expected Crash game to finish");

    send_ui_msg(&http, &base_url, chat_id, alice, "/crash_stats", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Статистика КРАШ-АВИАТОРА").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/crash_achievements", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Достижения").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/crash_history", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "История последних полетов").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/crash_top", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Топ-10 пилотов").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/crash_themes", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Выбери предпочитаемую тему").await;
}

#[tokio::test]
async fn e2e_stage5_exchange_cards_bunker_events() {
    std::env::set_var("KAZIK_FAST_ANIM", "1");
    std::env::set_var("KAZIK_TTS_OFFLINE", "1");

    let token = "123456:E2E_STAGE5_TOKEN";
    let ptg_state = Arc::new(PseudoTgState::new(token));
    let ptg_router = build_router(Arc::clone(&ptg_state));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    tokio::spawn(async move {
        axum::serve(listener, ptg_router).await.unwrap();
    });

    let dir = tempfile::tempdir().unwrap();
    let local_db_path = dir.path().join("test_stage5_db.json");

    let mut config = Config::from_env().unwrap();
    config.bot_token = token.to_string();
    config.db_backend = "local".to_string();
    config.local_db_path = local_db_path.to_string_lossy().to_string();
    config.telegram_api_url = Some(base_url.clone());
    config.disable_whitelist = true;
    config.creator_id = 5416583030;
    config.creator_ids = [5416583030].into_iter().collect();

    let db = init_db("local", &config.local_db_path, "", None).unwrap();
    let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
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
        Arc::clone(&db),
        Arc::clone(&user_mgr),
        Arc::clone(&cache),
        Arc::clone(&runtime_status),
    ));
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

    let http = reqwest::Client::new();
    let chat_id = -100999888777_i64;
    let alice = 500001_i64;
    let bob = 500002_i64;
    let charlie = 500003_i64;
    let creator = 5416583030_i64;

    user_mgr.update_user_field(chat_id, alice, "balance", json!(2_000_000)).await.unwrap();
    user_mgr.update_user_field(chat_id, bob, "balance", json!(2_000_000)).await.unwrap();
    user_mgr.update_user_field(chat_id, charlie, "balance", json!(2_000_000)).await.unwrap();
    user_mgr.update_user_field(chat_id, creator, "balance", json!(20_000_000)).await.unwrap();

    let bob_post = send_ui_msg(&http, &base_url, chat_id, bob, "всем привет", None).await;
    let bob_mid = bob_post["message"]["message_id"].as_i64().unwrap();

    // 1. Crypto exchange
    send_ui_msg(&http, &base_url, chat_id, alice, "/crypto", None).await;
    let cr_main = wait_bot_contains(&http, &base_url, chat_id, "SYROEZHKA CRYPTO EXCHANGE").await;
    let cr_mid = cr_main["message_id"].as_i64().unwrap();

    send_ui_msg(&http, &base_url, chat_id, alice, "/createcoin TST ТестКоин", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "успешно залистена на биржу").await;

    click_ui_cb(&http, &base_url, chat_id, alice, cr_mid, "crypto_market_0").await;
    let mkt = wait_bot_contains(&http, &base_url, chat_id, "ТЕКУЩИЕ КОТИРОВКИ").await;
    let mkt_mid = mkt["message_id"].as_i64().unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, mkt_mid, "cr_view_tst_0").await;
    let coin_view = wait_bot_contains(&http, &base_url, chat_id, "ТестКоин (TST)").await;
    assert_eq!(coin_view["media_type"].as_str(), Some("photo"));
    let coin_mid = coin_view["message_id"].as_i64().unwrap();

    click_ui_cb(&http, &base_url, chat_id, alice, coin_mid, "cr_do_buy_10_tst").await;
    tokio::time::sleep(Duration::from_millis(120)).await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/cr_send TST 5", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "Перевод завершен!").await;
    click_ui_cb(&http, &base_url, chat_id, alice, coin_mid, "cr_do_sell_all_tst").await;
    tokio::time::sleep(Duration::from_millis(120)).await;

    send_ui_msg(&http, &base_url, chat_id, creator, "/cr_price TST 333", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "TST").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "/cr_crash TST", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ТОТАЛЬНЫЙ КРАХ!").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "/cr_delcoin TST", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "успешно удалена с биржи").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "бан крипты", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "забанен на бирже").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "разбан крипты", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "разбанен на бирже").await;

    // 2. Stocks exchange
    send_ui_msg(&http, &base_url, chat_id, alice, "/stocks", None).await;
    let stk_menu = wait_bot_contains(&http, &base_url, chat_id, "ФОНДОВАЯ БИРЖА").await;
    let stk_mid = stk_menu["message_id"].as_i64().unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, stk_mid, "stk_view_chzp").await;
    let chzp_view = wait_bot_contains(&http, &base_url, chat_id, "ГазСыр (CHZP)").await;
    assert_eq!(chzp_view["media_type"].as_str(), Some("photo"));
    let chzp_mid = chzp_view["message_id"].as_i64().unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, chzp_mid, "stk_buy_1_chzp").await;
    tokio::time::sleep(Duration::from_millis(120)).await;
    click_ui_cb(&http, &base_url, chat_id, alice, chzp_mid, "stk_sell_all_chzp").await;
    tokio::time::sleep(Duration::from_millis(120)).await;

    // 3. Cards system + Economy bonus hook
    send_ui_msg(&http, &base_url, chat_id, alice, "/бк", None).await;
    let free_drop = wait_bot_contains(&http, &base_url, chat_id, "БЕСПЛАТНЫЙ КЕЙС (12ч) ОТКРЫТ!").await;
    assert_eq!(free_drop["media_type"].as_str(), Some("photo"));

    send_ui_msg(&http, &base_url, chat_id, creator, "/cases", None).await;
    let cases_msg = wait_bot_contains(&http, &base_url, chat_id, "МАГАЗИН КЕЙСОВ С КАРТОЧКАМИ").await;
    click_ui_cb(
        &http,
        &base_url,
        chat_id,
        creator,
        cases_msg["message_id"].as_i64().unwrap(),
        &format!("card_buy_common_case_{creator}"),
    )
    .await;
    wait_bot_contains(&http, &base_url, chat_id, "Простой Кейс <b>ОТКРЫТ!</b>").await;

    // Seed bathhouse set + shards for alice to verify /sets, /forge, /card_info, /card_duel, and /bonus hook
    user_mgr
        .update_user_field(
            chat_id,
            alice,
            "meme_cards",
            json!({ "meme_4": 1, "meme_5": 1, "meme_12": 1, "meme_20": 1, "meme_40": 1, "meme_1": 1 }),
        )
        .await
        .unwrap();
    user_mgr.update_user_field(chat_id, alice, "card_shards", json!(100)).await.unwrap();
    user_mgr.update_user_field(chat_id, bob, "meme_cards", json!({ "meme_4": 1 })).await.unwrap();

    send_ui_msg(&http, &base_url, chat_id, alice, "/sets", None).await;
    let sets_msg = wait_bot_contains(&http, &base_url, chat_id, "ТЕМАТИЧЕСКИЕ СЕТЫ КАРТОЧЕК").await;
    click_ui_cb(
        &http,
        &base_url,
        chat_id,
        alice,
        sets_msg["message_id"].as_i64().unwrap(),
        &format!("card_setclaim_bathhouse_{alice}"),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    let alice_after_set = user_mgr.get_user_data(chat_id, alice, None, None).await.unwrap();
    assert!(alice_after_set["card_shards"].as_i64().unwrap() >= 220);

    send_ui_msg(&http, &base_url, chat_id, alice, "/card_info 1", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Золотой Дракон").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/card_duel", Some(bob_mid)).await;
    let cduel_msg = wait_bot_contains(&http, &base_url, chat_id, "ВЫЗОВ НА КАРТОЧНУЮ ДУЭЛЬ!").await;
    let cduel_acc = find_cb_prefix(&cduel_msg, "cduel_acc_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, bob, cduel_msg["message_id"].as_i64().unwrap(), &cduel_acc).await;
    wait_bot_contains(&http, &base_url, chat_id, "ИТОГИ КАРТОЧНОЙ ДУЭЛИ").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/bonus", None).await;
    let bonus_btn_msg = wait_bot_contains(&http, &base_url, chat_id, "Нажмите кнопку ниже").await;
    let bonus_cb = find_cb_prefix(&bonus_btn_msg, "claim_bonus_").unwrap();
    click_ui_cb(&http, &base_url, chat_id, alice, bonus_btn_msg["message_id"].as_i64().unwrap(), &bonus_cb).await;
    wait_bot_contains(&http, &base_url, chat_id, "Бонус от карточек:").await;

    // 4. Bunker game
    send_ui_msg(&http, &base_url, chat_id, creator, "/bunker", None).await;
    let bnk_lobby = wait_bot_contains(&http, &base_url, chat_id, "БУНКЕР · НАБОР В УБЕЖИЩЕ").await;
    let bnk_mid = bnk_lobby["message_id"].as_i64().unwrap();
    let bnk_add_bot = find_cb_prefix(&bnk_lobby, "bnk:add_bot:").unwrap();
    click_ui_cb(&http, &base_url, chat_id, creator, bnk_mid, &bnk_add_bot).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    let bnk_start = find_cb_prefix(&bnk_lobby, "bnk:start:").unwrap();
    click_ui_cb(&http, &base_url, chat_id, creator, bnk_mid, &bnk_start).await;
    wait_bot_contains(&http, &base_url, creator, "ЛИЧНОЕ ДЕЛО").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "/bunker_stop", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Партия «Бункер» остановлена").await;

    // 5. Hunger Games
    let alice_post = send_ui_msg(&http, &base_url, chat_id, alice, "хочу быть фронтменом", None).await;
    let alice_mid = alice_post["message"]["message_id"].as_i64().unwrap();
    send_ui_msg(&http, &base_url, chat_id, creator, "/фронтмен", Some(alice_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "теперь официально <b>Фронтмен</b>").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/hg_create 1000", None).await;
    let hg_lobby = wait_bot_contains(&http, &base_url, chat_id, "ГОЛОДНЫЕ ИГРЫ НАЧИНАЮТСЯ!").await;
    let hg_mid = hg_lobby["message_id"].as_i64().unwrap();
    let hg_join = format!("hg_join_{chat_id}");
    click_ui_cb(&http, &base_url, chat_id, alice, hg_mid, &hg_join).await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    click_ui_cb(&http, &base_url, chat_id, bob, hg_mid, &hg_join).await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    click_ui_cb(&http, &base_url, chat_id, charlie, hg_mid, &hg_join).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    click_ui_cb(&http, &base_url, chat_id, alice, hg_mid, &format!("hg_start_{chat_id}")).await;
    wait_bot_contains(&http, &base_url, chat_id, "ПОБЕДИТЕЛЬ ГОЛОДНЫХ ИГР").await;

    // 6. Court
    send_ui_msg(&http, &base_url, chat_id, creator, "назначить судью", Some(alice_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "назначен официальным судьей").await;
    send_ui_msg(&http, &base_url, chat_id, charlie, "подать иск Кража сыра", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "ИСК ПОДАН!").await;
    let bob_bal_before = user_mgr.get_user_data(chat_id, bob, None, None).await.unwrap()["balance"]
        .as_i64()
        .unwrap();
    send_ui_msg(&http, &base_url, chat_id, alice, "приговор 500", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "СУДЕБНЫЙ ПРИГОВОР!").await;
    let bob_bal_after = user_mgr.get_user_data(chat_id, bob, None, None).await.unwrap()["balance"]
        .as_i64()
        .unwrap();
    assert_eq!(bob_bal_before - bob_bal_after, 500);

    // 7. Battle Pass
    let (bp_lvl, leveled_up) = kazik_core::handlers::battle_pass::add_bp_xp(&state, chat_id, alice, 1200).await;
    assert_eq!(bp_lvl, 2);
    assert!(leveled_up);
    send_ui_msg(&http, &base_url, chat_id, alice, "/bp", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Боевой пропуск — Сезон 1").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/quests", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Ежедневные задания").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/bp_buy", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Premium Боевой пропуск активирован").await;
}

#[tokio::test]
async fn e2e_stage6_admin_stats_moderation_backup() {
    let token = "123456:E2E_STAGE6_TOKEN";
    let ptg_state = Arc::new(PseudoTgState::new(token));
    let ptg_router = build_router(Arc::clone(&ptg_state));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    tokio::spawn(async move {
        axum::serve(listener, ptg_router).await.unwrap();
    });

    let dir = tempfile::tempdir().unwrap();
    let local_db_path = dir.path().join("test_stage6_db.json");

    let mut config = Config::from_env().unwrap();
    config.bot_token = token.to_string();
    config.db_backend = "local".to_string();
    config.local_db_path = local_db_path.to_string_lossy().to_string();
    config.telegram_api_url = Some(base_url.clone());
    config.disable_whitelist = true;
    config.creator_id = 5416583030;
    config.creator_ids = [5416583030].into_iter().collect();

    let db = init_db("local", &config.local_db_path, "", None).unwrap();
    let user_mgr = Arc::new(UserManager::new(Arc::clone(&db)));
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
        Arc::clone(&db),
        Arc::clone(&user_mgr),
        Arc::clone(&cache),
        Arc::clone(&runtime_status),
    ));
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

    let http = reqwest::Client::new();
    let chat_id = -100666555444_i64;
    let alice = 600001_i64;
    let bob = 600002_i64;
    let creator = 5416583030_i64;

    state
        .add_to_whitelist(chat_id, "Тестовая Сырная Группа")
        .await;
    user_mgr
        .update_user_field(chat_id, alice, "balance", json!(500_000))
        .await
        .unwrap();
    user_mgr
        .update_user_field(chat_id, bob, "balance", json!(500_000))
        .await
        .unwrap();

    // Ensure creator has a known_chats mapping by sending a normal group message
    send_ui_msg(&http, &base_url, chat_id, creator, "проверка связи", None).await;
    tokio::time::sleep(Duration::from_millis(80)).await;

    // 1. Group management: rules, notes, welcome, bio, feedback, news
    send_ui_msg(&http, &base_url, chat_id, creator, "+правила Играйте дружно и без читов", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Правила чата успешно сохранены").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/rules", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Играйте дружно и без читов").await;

    send_ui_msg(&http, &base_url, chat_id, creator, "!заметка сырный_код Код доступа: 777", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Заметка <code>?сырный_код</code> сохранена").await;
    send_ui_msg(&http, &base_url, chat_id, alice, "?сырный_код", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Код доступа: 777").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/bio Люблю сыроежки", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Биография обновлена").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/suggest Добавить золотой сыр", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Ваше сообщение успешно отправлено Создателю").await;
    wait_bot_contains(&http, &base_url, creator, "ПРЕДЛОЖЕНИЕ / ОТЗЫВ").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/bug Тестовый баг в казино", None).await;
    let bug_ack = wait_bot_contains(&http, &base_url, chat_id, "Баг-репорт отправлен!").await;
    let bug_ack_txt = bug_ack["text"].as_str().unwrap_or("");
    assert!(bug_ack_txt.contains("если шуточные репорты, то вы получите варн"));
    assert!(!bug_ack_txt.to_lowercase().contains("в лс"));
    wait_bot_contains(&http, &base_url, creator, "БАГ-РЕПОРТ").await;

    send_ui_msg(&http, &base_url, chat_id, alice, "/news", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "ПОСЛЕДНИЕ ОБНОВЛЕНИЯ КАЗИКА").await;

    // 2. Chat stats batching & /top
    let bob_post = send_ui_msg(&http, &base_url, chat_id, bob, "сообщение для статистики", None).await;
    let bob_mid = bob_post["message"]["message_id"].as_i64().unwrap();
    send_ui_msg(&http, &base_url, chat_id, alice, "ещё одно сообщение в чат", None).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    kazik_core::handlers::chat_stats::flush_stats_now(&state).await;
    send_ui_msg(&http, &base_url, chat_id, alice, "/top", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Топ самых активных").await;

    // 3. PM sync (/chats)
    send_ui_msg(&http, &base_url, creator, creator, "/chats", None).await;
    let chats_msg = wait_bot_contains(&http, &base_url, creator, "Синхронизация профиля").await;
    let sync_cb = format!("sync_set_{chat_id}");
    click_ui_cb(&http, &base_url, creator, creator, chats_msg["message_id"].as_i64().unwrap(), &sync_cb).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(user_mgr.load_user_primary_chat(creator).await, Some(chat_id));

    // 4. Moderation (warn, mute, unmute)
    send_ui_msg(&http, &base_url, chat_id, creator, "!варн Флуд", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "предупреждение (<b>1/3</b>)").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "!мут 5 Тест", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "получает мут на <b>5 мин.</b>").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "!размут", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "теперь может говорить").await;

    // 5. Creator commands: /dictors, /setchance, /nalog, /addmoney, /db_backup, /db_backups
    send_ui_msg(&http, &base_url, chat_id, creator, "/dictors", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "КАТАЛОГ ДИКТОРОВ").await;

    send_ui_msg(&http, &base_url, chat_id, creator, "/setchance slots 65", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "шанс победы: <b>65%</b>").await;

    send_ui_msg(&http, &base_url, chat_id, creator, "/nalog 12", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Налог установлен на 12%").await;

    send_ui_msg(&http, &base_url, chat_id, creator, "/addmoney 5000", Some(bob_mid)).await;
    wait_bot_contains(&http, &base_url, chat_id, "Выдано").await;
    let bob_after_add = user_mgr.get_user_data(chat_id, bob, None, None).await.unwrap();
    assert_eq!(bob_after_add["balance"].as_i64().unwrap(), 505_000);

    send_ui_msg(&http, &base_url, creator, creator, "/db_backup", None).await;
    let backup_reply = wait_bot_contains(&http, &base_url, creator, "Резервная копия базы данных успешно создана").await;
    assert!(backup_reply["text"].as_str().unwrap_or("").contains("backup_"));
    send_ui_msg(&http, &base_url, creator, creator, "/db_backups", None).await;
    wait_bot_contains(&http, &base_url, creator, "Доступные резервные копии").await;

    // 6. Admin Dashboard navigation in PM
    send_ui_msg(&http, &base_url, creator, creator, "/admin", None).await;
    let adm_msg = wait_bot_contains(&http, &base_url, creator, "Панель Создателя: Выберите чат").await;
    let adm_mid = adm_msg["message_id"].as_i64().unwrap();
    click_ui_cb(&http, &base_url, creator, creator, adm_mid, "db_glob_0").await;
    wait_bot_contains(&http, &base_url, creator, "Глобальные настройки бота").await;
    click_ui_cb(&http, &base_url, creator, creator, adm_mid, "db_sc_0").await;
    wait_bot_contains(&http, &base_url, creator, "Панель Создателя: Выберите чат").await;

    // 7. Season rotation & hard wipe creator commands (preserving dictors)
    user_mgr
        .update_user_field(chat_id, alice, "inventory", json!({ "dictor_1": 1, "semechki": 5 }))
        .await
        .unwrap();
    send_ui_msg(&http, &base_url, chat_id, creator, "/force_season_rotate cozy_autumn", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Принудительная ротация на cozy_autumn выполнена").await;
    send_ui_msg(&http, &base_url, chat_id, creator, "/hard_wipe", None).await;
    wait_bot_contains(&http, &base_url, chat_id, "Полный вайп завершен!").await;
    let alice_after_wipe = user_mgr.get_user_data(chat_id, alice, None, None).await.unwrap();
    assert_eq!(alice_after_wipe["balance"].as_i64().unwrap(), 500);
    assert_eq!(alice_after_wipe["inventory"]["dictor_1"].as_i64(), Some(1));
    assert!(alice_after_wipe["inventory"].get("semechki").is_none());
}
