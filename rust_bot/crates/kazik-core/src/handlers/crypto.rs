use bytes::Bytes;
use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, InlineKeyboardButton,
    InlineKeyboardMarkup, Message, SendMessageParams,
};
use rand::Rng;
use serde_json::{json, Map, Value};
use tracing::error;

use crate::chart_render::{render_crypto_coin_chart, render_crypto_global_chart};
use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::state::AppState;

pub fn fmt_dots(num: f64) -> String {
    let n = num.round() as i64;
    let neg = n < 0;
    let s = n.unsigned_abs().to_string();
    let mut rev = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            rev.push('.');
        }
        rev.push(ch);
    }
    if neg {
        rev.push('-');
    }
    rev.chars().rev().collect()
}

pub async fn get_crypto_config(state: &AppState) -> Value {
    if let Ok(Some(doc)) = state.db.get_doc("bot_settings/crypto_config").await {
        return doc;
    }
    let def = json!({ "listing_price": 0 });
    let _ = state.db.set_doc("bot_settings/crypto_config", def.clone(), false).await;
    def
}

pub async fn get_all_coins(state: &AppState) -> Map<String, Value> {
    let _guard = state.crypto_lock.lock().await;
    get_all_coins_locked(state).await
}

pub async fn get_all_coins_locked(state: &AppState) -> Map<String, Value> {
    let current_time = now_secs() as i64;

    if let Ok(Some(doc)) = state.db.get_doc("bot_settings/crypto_coins").await {
        let mut coins = doc
            .get("coins")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let last_update = doc.get("last_update").and_then(|v| v.as_i64()).unwrap_or(0);

        if last_update > 0 && current_time - last_update >= 600 {
            let elapsed = current_time - last_update;
            let ticks = (elapsed / 600).min(100);
            if ticks > 0 {
                {
                    let mut rng = rand::thread_rng();
                    for _ in 0..ticks {
                        for coin_val in coins.values_mut() {
                            let Some(coin_obj) = coin_val.as_object_mut() else {
                                continue;
                            };
                            let mut prices: Vec<f64> = coin_obj
                                .get("prices")
                                .and_then(|v| v.as_array())
                                .map(|arr| arr.iter().filter_map(|x| x.as_f64()).collect())
                                .unwrap_or_default();
                            if prices.is_empty() {
                                prices.push(rng.gen_range(100..=500) as f64);
                            }
                            let last_price = *prices.last().unwrap();
                            let is_up = rng.gen_bool(0.5);
                            let pct = rng.gen_range(0.01..=0.05);
                            let mut change = (last_price * pct) as i64;
                            if change == 0 {
                                change = rng.gen_range(1..=3);
                            }
                            let new_price = if is_up {
                                (last_price as i64 + change).max(1) as f64
                            } else {
                                (last_price as i64 - change).max(1) as f64
                            };
                            prices.push(new_price);
                            if prices.len() > 30 {
                                prices.remove(0);
                            }
                            coin_obj.insert("prices".to_string(), json!(prices));
                        }
                    }
                }
                let new_last_update = current_time - (elapsed % 600);
                let _ = state
                    .db
                    .set_doc(
                        "bot_settings/crypto_coins",
                        json!({
                            "coins": coins.clone(),
                            "last_update": new_last_update
                        }),
                        true,
                    )
                    .await;
            }
        }
        return coins;
    }

    let (p1, p2) = {
        let mut rng = rand::thread_rng();
        (rng.gen_range(100..=500), rng.gen_range(100..=500))
    };
    let mut default_coins = Map::new();
    default_coins.insert(
        "chsyr".to_string(),
        json!({
            "name": "Китайская Сыроежка",
            "ticker": "CH_SYR",
            "prices": [p1],
            "creator": 0
        }),
    );
    default_coins.insert(
        "espsyr".to_string(),
        json!({
            "name": "Испанская Сыроежка",
            "ticker": "ESP_SYR",
            "prices": [p2],
            "creator": 0
        }),
    );
    let _ = state
        .db
        .set_doc(
            "bot_settings/crypto_coins",
            json!({
                "coins": default_coins.clone(),
                "last_update": current_time
            }),
            true,
        )
        .await;
    default_coins
}

pub async fn save_coins_locked(state: &AppState, coins: &Map<String, Value>) -> bool {
    state
        .db
        .set_doc(
            "bot_settings/crypto_coins",
            json!({ "coins": coins }),
            true,
        )
        .await
        .is_ok()
}

pub async fn update_coins(state: &AppState, coins: &Map<String, Value>) -> bool {
    let _guard = state.crypto_lock.lock().await;
    save_coins_locked(state, coins).await
}

fn generate_single_chart_cached(state: &AppState, coin_name: &str, ticker: &str, prices: &[f64]) -> Vec<u8> {
    let cache_key = format!("crypto_chart_{coin_name}_{ticker}_{prices:?}");
    if let Some(val) = state.cache.get(&cache_key) {
        if let Some(b64) = val.as_str() {
            if let Ok(bytes) = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64) {
                return bytes;
            }
        }
    }
    let bytes = render_crypto_coin_chart(coin_name, ticker, prices).unwrap_or_default();
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
    state.cache.set(&cache_key, json!(b64), Some(300.0));
    bytes
}

fn generate_global_chart_cached(state: &AppState, coins: &Map<String, Value>) -> Vec<u8> {
    let mut series: Vec<(String, Vec<f64>)> = Vec::new();
    let mut sig = String::new();
    for (_cid, data) in coins.iter().take(6) {
        let ticker = data
            .get("ticker")
            .and_then(|v| v.as_str())
            .unwrap_or("COIN")
            .to_string();
        let prices: Vec<f64> = data
            .get("prices")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
            .unwrap_or_default();
        if !prices.is_empty() {
            sig.push_str(&format!("{ticker}:{prices:?};"));
            series.push((ticker, prices));
        }
    }
    let cache_key = format!("crypto_global_{sig}");
    if let Some(val) = state.cache.get(&cache_key) {
        if let Some(b64) = val.as_str() {
            if let Ok(bytes) = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64) {
                return bytes;
            }
        }
    }
    let bytes = render_crypto_global_chart(&series).unwrap_or_default();
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
    state.cache.set(&cache_key, json!(b64), Some(300.0));
    bytes
}

async fn check_ban(state: &AppState, chat_id: i64, user_id: i64) -> bool {
    match state.user_mgr.get_user_data(chat_id, user_id, None, None).await {
        Ok(d) => d.get("crypto_banned").and_then(|v| v.as_bool()).unwrap_or(false),
        Err(_) => false,
    }
}

fn get_crypto_main_kb() -> InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button("📈 Состояние рынка", "crypto_market_0")
        .button("💼 Мой портфель", "crypto_portfolio")
        .button("🪙 Листинг монеты", "crypto_create")
        .adjust(1)
        .as_markup()
}

async fn smart_edit(
    bot: &BotClient,
    cb: &CallbackQuery,
    text: &str,
    markup: InlineKeyboardMarkup,
) {
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let has_photo = msg
        .photo
        .as_ref()
        .and_then(|v| v.as_array())
        .is_some_and(|p| !p.is_empty());
    if has_photo {
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let _ = bot
            .send_message(SendMessageParams::new(chat_id, text).markup(Some(markup)))
            .await;
        return;
    }
    let _ = bot
        .edit_message_text(
            EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(markup)),
        )
        .await;
}

pub async fn cmd_crypto_ban(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id {
        return;
    }
    let Some(reply) = &message.reply_to_message else { return };
    let Some(target) = &reply.from else { return };
    let _ = state
        .user_mgr
        .update_user_field(message.chat.id, target.id, "crypto_banned", json!(true))
        .await;
    let _ = bot
        .send_html(
            message.chat.id,
            format!("🔨 <b>{}</b> забанен на бирже.", escape_html(&target.full_name())),
        )
        .await;
}

pub async fn cmd_crypto_unban(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id {
        return;
    }
    let Some(reply) = &message.reply_to_message else { return };
    let Some(target) = &reply.from else { return };
    let _ = state
        .user_mgr
        .update_user_field(message.chat.id, target.id, "crypto_banned", json!(false))
        .await;
    let _ = bot
        .send_html(
            message.chat.id,
            format!("✅ <b>{}</b> разбанен на бирже.", escape_html(&target.full_name())),
        )
        .await;
}

pub async fn cmd_cr_crash(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id {
        return;
    }
    let chat_id = message.chat.id;
    let Some(ticker_arg) = raw_args.split_whitespace().next() else {
        let _ = bot
            .send_html(chat_id, "⚠️ Использование: /cr_crash [ТИКЕР]")
            .await;
        return;
    };
    let ticker = ticker_arg.to_lowercase();
    let msg_to_send = {
        let _guard = state.crypto_lock.lock().await;
        let mut coins = get_all_coins_locked(state).await;
        if let Some(coin_val) = coins.get_mut(&ticker) {
            if let Some(coin_obj) = coin_val.as_object_mut() {
                let mut prices: Vec<f64> = coin_obj
                    .get("prices")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                    .unwrap_or_else(|| vec![100.0]);
                let old_p = *prices.last().unwrap_or(&100.0);
                let new_price = {
                    let mut rng = rand::thread_rng();
                    ((old_p * rng.gen_range(0.01..=0.10)) as i64).max(1) as f64
                };
                prices.push(new_price);
                if prices.len() > 30 {
                    prices.remove(0);
                }
                coin_obj.insert("prices".to_string(), json!(prices));
                save_coins_locked(state, &coins).await;
                format!(
                    "📉📉📉 ТОТАЛЬНЫЙ КРАХ! Рынок в ужасе! {} рухнул до {} сыр.",
                    escape_html(&ticker.to_uppercase()),
                    fmt_dots(new_price)
                )
            } else {
                "❌ Монета повреждена в базе данных.".to_string()
            }
        } else {
            "❌ Монета не найдена в базе данных.".to_string()
        }
    };
    let _ = bot.send_html(chat_id, msg_to_send).await;
}

pub async fn cmd_cr_price(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id {
        return;
    }
    let chat_id = message.chat.id;
    let parts: Vec<&str> = raw_args.split_whitespace().collect();
    if parts.len() < 2 {
        let _ = bot
            .send_html(
                chat_id,
                "⚠️ Использование: /cr_price [ТИКЕР] [НОВАЯ_ЦЕНА]\n💡 <i>Можно + или -</i>",
            )
            .await;
        return;
    }
    let ticker = parts[0].to_lowercase();
    let val_str = parts[1];
    let msg_txt = {
        let _guard = state.crypto_lock.lock().await;
        let mut coins = get_all_coins_locked(state).await;
        if let Some(coin_val) = coins.get_mut(&ticker) {
            if let Some(coin_obj) = coin_val.as_object_mut() {
                let mut prices: Vec<f64> = coin_obj
                    .get("prices")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                    .unwrap_or_else(|| vec![100.0]);
                let old_p = *prices.last().unwrap_or(&100.0) as i64;
                let parsed = if let Some(rest) = val_str.strip_prefix('+') {
                    rest.parse::<i64>().map(|v| old_p.saturating_add(v))
                } else if let Some(rest) = val_str.strip_prefix('-') {
                    rest.parse::<i64>().map(|v| old_p.saturating_sub(v))
                } else {
                    val_str.parse::<i64>()
                };
                let Ok(raw_new) = parsed else {
                    drop(_guard);
                    let _ = bot
                        .send_html(chat_id, "❌ Укажите корректное число для цены.")
                        .await;
                    return;
                };
                let new_price = raw_new.max(1) as f64;
                prices.push(new_price);
                if prices.len() > 30 {
                    prices.remove(0);
                }
                coin_obj.insert("prices".to_string(), json!(prices));
                save_coins_locked(state, &coins).await;
                let t_esc = escape_html(&ticker.to_uppercase());
                if (new_price as i64) > old_p {
                    format!(
                        "🚀 Админский ПАМП! Курс {t_esc} взлетел до {} сыр.",
                        fmt_dots(new_price)
                    )
                } else if (new_price as i64) < old_p {
                    format!(
                        "📉 Админский ДАМП! Курс {t_esc} опущен до {} сыр.",
                        fmt_dots(new_price)
                    )
                } else {
                    format!(
                        "⚖️ Курс {t_esc} установлен ровно на {} сыр.",
                        fmt_dots(new_price)
                    )
                }
            } else {
                "❌ Монета повреждена в базе данных.".to_string()
            }
        } else {
            "❌ Монета не найдена в базе данных.".to_string()
        }
    };
    let _ = bot.send_html(chat_id, msg_txt).await;
}

pub async fn cmd_create_coin(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    if check_ban(state, chat_id, user_id).await {
        return;
    }
    let parts: Vec<&str> = raw_args.splitn(2, char::is_whitespace).collect();
    if parts.len() < 2 || parts[0].trim().is_empty() || parts[1].trim().is_empty() {
        let _ = bot
            .send_html(
                chat_id,
                "ℹ️ Использование: /createcoin [ТИКЕР] [Название]\n<i>Цена будет выдана случайно от 100 до 500.</i>",
            )
            .await;
        return;
    }
    let raw_ticker = parts[0].trim();
    if !(2..=10).contains(&raw_ticker.len()) || !raw_ticker.bytes().all(|b| b.is_ascii_alphanumeric()) {
        let _ = bot
            .send_html(
                chat_id,
                "❌ Тикер должен содержать от 2 до 10 латинских букв или цифр (A-Z, 0-9).",
            )
            .await;
        return;
    }
    let ticker = raw_ticker.to_lowercase();
    let name_raw: String = parts[1].trim().chars().take(32).collect();
    let name = escape_html(&name_raw);
    let start_price = {
        let mut rng = rand::thread_rng();
        rng.gen_range(100..=500)
    };

    let err_msg = {
        let _guard = state.crypto_lock.lock().await;
        let mut coins = get_all_coins_locked(state).await;
        if coins.contains_key(&ticker) {
            Some("❌ Этот тикер уже занят другой монетой.")
        } else if coins
            .values()
            .filter(|c| c.get("creator").and_then(|v| v.as_i64()) == Some(user_id))
            .count()
            >= 2
        {
            Some("❌ Достигнут лимит: вы можете создать максимум 2 монеты.")
        } else {
            coins.insert(
                ticker.clone(),
                json!({
                    "name": name,
                    "ticker": ticker.to_uppercase(),
                    "prices": [start_price],
                    "creator": user_id,
                }),
            );
            save_coins_locked(state, &coins).await;
            None
        }
    };
    if let Some(msg) = err_msg {
        let _ = bot.send_html(chat_id, msg).await;
        return;
    }
    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🚀 Монета <b>{name}</b> ({}) успешно залистена на биржу!\n\
                 💰 Стартовая цена (случайная): {} сыр.\n\
                 🆓 Стоимость листинга: 0 сыр (Бесплатно)",
                ticker.to_uppercase(),
                fmt_dots(start_price as f64)
            ),
        )
        .await;
}

pub async fn cmd_cr_send(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    if check_ban(state, chat_id, user_id).await {
        return;
    }
    let Some(reply) = &message.reply_to_message else { return };
    let Some(target) = &reply.from else { return };
    if user_id == target.id {
        let _ = bot
            .send_html(chat_id, "❌ Нельзя переводить крипту самому себе.")
            .await;
        return;
    }
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if args.len() < 2 {
        let _ = bot
            .send_html(chat_id, "ℹ️ Использование: /cr_send [ТИКЕР] [Сумма]")
            .await;
        return;
    }
    let ticker = args[0].to_uppercase();
    let Ok(amount) = args[1].parse::<i64>() else {
        let _ = bot.send_html(chat_id, "❌ Сумма должна быть числом.").await;
        return;
    };
    if amount < 2 {
        let _ = bot
            .send_html(chat_id, "❌ Минимальная сумма перевода — 2 монеты (с учетом комиссии).")
            .await;
        return;
    }

    let coin_id = ticker.to_lowercase();
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let (id1, id2) = state.user_mgr.ordered_user_pair(eff_cid, user_id, target.id);
    let lock1 = state.user_mgr.get_user_lock(eff_cid, id1);
    let lock2 = state.user_mgr.get_user_lock(eff_cid, id2);
    let _g1 = lock1.lock().await;
    let _g2 = lock2.lock().await;

    let Ok(mut ud) = state
        .user_mgr
        .get_user_data_locked(eff_cid, user_id, None, None)
        .await
    else {
        return;
    };
    let mut port = ud
        .get("crypto_portfolio")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let cur_qty = port.get(&coin_id).and_then(|v| v.as_i64()).unwrap_or(0);
    if cur_qty < amount {
        drop(_g2);
        drop(_g1);
        let _ = bot
            .send_html(chat_id, format!("❌ На вашем балансе недостаточно {}.", escape_html(&ticker)))
            .await;
        return;
    }

    let new_sender_qty = cur_qty - amount;
    if new_sender_qty <= 0 {
        port.remove(&coin_id);
    } else {
        port.insert(coin_id.clone(), json!(new_sender_qty));
    }

    let tax = ((amount as f64) * 0.10) as i64;
    let tax = tax.max(1);
    let final_amt = amount - tax;

    let Ok(mut rd) = state
        .user_mgr
        .get_user_data_locked(eff_cid, target.id, None, None)
        .await
    else {
        return;
    };
    let mut r_port = rd
        .get("crypto_portfolio")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let r_cur = r_port.get(&coin_id).and_then(|v| v.as_i64()).unwrap_or(0);
    let Some(new_r_qty) = r_cur.checked_add(final_amt) else {
        drop(_g2);
        drop(_g1);
        let _ = bot
            .send_html(chat_id, "❌ Переполнение криптокошелька получателя.")
            .await;
        return;
    };
    r_port.insert(coin_id.clone(), json!(new_r_qty));

    ud["crypto_portfolio"] = Value::Object(port);
    rd["crypto_portfolio"] = Value::Object(r_port);
    state.user_mgr.set_in_cache(eff_cid, user_id, ud).await;
    state.user_mgr.mark_dirty(eff_cid, user_id);
    state.user_mgr.set_in_cache(eff_cid, target.id, rd).await;
    state.user_mgr.mark_dirty(eff_cid, target.id);
    drop(_g2);
    drop(_g1);
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, target.id).await;

    let _ = bot
        .send_html(
            chat_id,
            format!(
                "💸 Перевод завершен! Получено: <b>{}</b> {} (налог 10%).",
                fmt_dots(final_amt as f64),
                escape_html(&ticker)
            ),
        )
        .await;
}

pub async fn cmd_cr_delcoin(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id {
        return;
    }
    let chat_id = message.chat.id;
    let Some(ticker_arg) = raw_args.split_whitespace().next() else {
        let _ = bot
            .send_html(chat_id, "Укажите тикер монеты: <code>/cr_delcoin [тикер]</code>")
            .await;
        return;
    };
    let ticker = ticker_arg.to_lowercase();
    let coin_val = {
        let _guard = state.crypto_lock.lock().await;
        let mut coins = get_all_coins_locked(state).await;
        let Some(cv) = coins.remove(&ticker) else {
            drop(_guard);
            let _ = bot.send_html(chat_id, "❌ Такая монета не найдена.").await;
            return;
        };
        if !save_coins_locked(state, &coins).await {
            drop(_guard);
            error!("Failed to remove coin {ticker}");
            let _ = bot.send_html(chat_id, "❌ Ошибка удаления.").await;
            return;
        }
        cv
    };
    let last_price = coin_val
        .get("prices")
        .and_then(|v| v.as_array())
        .and_then(|a| a.last())
        .and_then(|v| v.as_f64())
        .unwrap_or(100.0) as i64;

    let mut refunded_count = 0_i64;
    let mut total_refund = 0_i64;
    let mut chat_ids: Vec<String> = state
        .db
        .list_collection("chats")
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let cur_cid_str = chat_id.to_string();
    if !chat_ids.contains(&cur_cid_str) {
        chat_ids.push(cur_cid_str);
    }

    for cid_str in chat_ids {
        let Ok(users_docs) = state.db.list_collection(&format!("chats/{cid_str}/users")).await else {
            continue;
        };
        for (uid_str, u_data) in users_docs {
            let qty = u_data
                .get("crypto_portfolio")
                .and_then(|v| v.get(&ticker))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if qty <= 0 {
                continue;
            }
            if let (Ok(cid_num), Ok(uid_num)) = (cid_str.parse::<i64>(), uid_str.parse::<i64>()) {
                let eff_cid = state.user_mgr.resolve_chat_id(cid_num, uid_num);
                let lock = state.user_mgr.get_user_lock(eff_cid, uid_num);
                let _g = lock.lock().await;
                if let Ok(mut ud) = state.user_mgr.get_user_data_locked(eff_cid, uid_num, None, None).await {
                    let mut port = ud
                        .get("crypto_portfolio")
                        .and_then(|v| v.as_object())
                        .cloned()
                        .unwrap_or_default();
                    let cur_qty = port.get(&ticker).and_then(|v| v.as_i64()).unwrap_or(0);
                    if cur_qty > 0 {
                        let refund_amount = cur_qty.saturating_mul(last_price);
                        port.remove(&ticker);
                        let cur_bal = ud.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
                        ud["balance"] = json!(cur_bal.saturating_add(refund_amount));
                        ud["crypto_portfolio"] = Value::Object(port);
                        state.user_mgr.set_in_cache(eff_cid, uid_num, ud).await;
                        state.user_mgr.mark_dirty(eff_cid, uid_num);
                        refunded_count += 1;
                        total_refund = total_refund.saturating_add(refund_amount);
                    }
                }
                drop(_g);
                let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, uid_num).await;
            }
        }
    }

    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🗑 Монета <b>{}</b> была успешно удалена с биржи (делистинг).\n\
                 💰 Средства возвращены {refunded_count} игрокам (всего {} сыр. по цене {} за монету).",
                escape_html(&ticker.to_uppercase()),
                fmt_dots(total_refund as f64),
                fmt_dots(last_price as f64)
            ),
        )
        .await;
}

pub async fn cmd_crypto_main(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if check_ban(state, message.chat.id, user.id).await {
        return;
    }
    let _ = bot
        .send_message(
            SendMessageParams::new(
                message.chat.id,
                "📊 <b>SYROEZHKA CRYPTO EXCHANGE</b>\n\nВыбери раздел:",
            )
            .markup(Some(get_crypto_main_kb())),
        )
        .await;
}

pub async fn handle_crypto_callback(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    if data == "crypto_main" {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        smart_edit(
            bot,
            cb,
            "📊 <b>SYROEZHKA CRYPTO EXCHANGE</b>\n\nГлавное меню.",
            get_crypto_main_kb(),
        )
        .await;
        return;
    }

    if let Some(page_str) = data.strip_prefix("crypto_market_") {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        let coins = get_all_coins(state).await;
        let per_page = 5_usize;
        let items: Vec<(String, Value)> = coins.into_iter().collect();
        let total_pages = items.len().div_ceil(per_page).max(1);
        let page = page_str.parse::<usize>().unwrap_or(0).min(total_pages - 1);
        let start = page * per_page;
        let end = (start + per_page).min(items.len());

        let mut text = String::from("📊 <b>ТЕКУЩИЕ КОТИРОВКИ</b>\n\n");
        if items.is_empty() {
            text.push_str("Рынок пуст. Станьте первым, кто выпустит монету!");
        }
        let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
        for (cid, coin) in &items[start..end] {
            let prices: Vec<f64> = coin
                .get("prices")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                .unwrap_or_else(|| vec![100.0]);
            let curr = *prices.last().unwrap_or(&100.0);
            let prev = if prices.len() > 1 {
                prices[prices.len() - 2]
            } else {
                curr
            };
            let emoji = if curr >= prev { "🚀" } else { "🩸" };
            let ticker = escape_html(coin.get("ticker").and_then(|v| v.as_str()).unwrap_or(cid));
            text.push_str(&format!("<b>{ticker}</b>: {} сыр. {emoji}\n", fmt_dots(curr)));
            rows.push(vec![InlineKeyboardButton {
                text: format!("{ticker} | {}", fmt_dots(curr)),
                callback_data: Some(format!("cr_view_{cid}_{page}")),
                url: None,
                web_app: None,
            }]);
        }

        let mut nav_row: Vec<InlineKeyboardButton> = Vec::new();
        if page > 0 {
            nav_row.push(InlineKeyboardButton {
                text: "⬅️ Пред.".into(),
                callback_data: Some(format!("crypto_market_{}", page - 1)),
                url: None,
                web_app: None,
            });
        }
        if total_pages > 1 {
            nav_row.push(InlineKeyboardButton {
                text: format!("[ {} / {total_pages} ]", page + 1),
                callback_data: Some("ignore".into()),
                url: None,
                web_app: None,
            });
        }
        if page + 1 < total_pages {
            nav_row.push(InlineKeyboardButton {
                text: "След. ➡️".into(),
                callback_data: Some(format!("crypto_market_{}", page + 1)),
                url: None,
                web_app: None,
            });
        }
        if !nav_row.is_empty() {
            rows.push(nav_row);
        }
        rows.push(vec![InlineKeyboardButton {
            text: "📉 Общий индекс".into(),
            callback_data: Some("crypto_global_chart".into()),
            url: None,
            web_app: None,
        }]);
        rows.push(vec![InlineKeyboardButton {
            text: "⬅️ Назад в меню".into(),
            callback_data: Some("crypto_main".into()),
            url: None,
            web_app: None,
        }]);

        smart_edit(
            bot,
            cb,
            &text,
            InlineKeyboardMarkup {
                inline_keyboard: rows,
            },
        )
        .await;
        return;
    }

    if data == "crypto_global_chart" {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        let coins = get_all_coins(state).await;
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let chart_bytes = generate_global_chart_cached(state, &coins);
        let kb = InlineKeyboardBuilder::new()
            .button("⬅️ К списку монет", "crypto_market_0")
            .as_markup();
        let _ = bot
            .send_photo(
                chat_id,
                "global.png",
                Bytes::from(chart_bytes),
                Some("🌐 <b>Глобальное состояние рынка</b>"),
                Some(&kb),
            )
            .await;
        return;
    }

    if let Some(rest) = data.strip_prefix("cr_view_") {
        let (cid, page) = if let Some((l, r)) = rest.rsplit_once('_') {
            if r.parse::<usize>().is_ok() {
                (l.to_string(), r.to_string())
            } else {
                (rest.to_string(), "0".to_string())
            }
        } else {
            (rest.to_string(), "0".to_string())
        };
        send_or_update_coin_view(state, bot, cb, &cid, &page, true).await;
        return;
    }

    if let Some(rest) = data.strip_prefix("cr_do_") {
        if check_ban(state, chat_id, user_id).await {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Вы забанены на криптобирже."), true)
                .await;
            return;
        }
        let parts: Vec<&str> = rest.splitn(3, '_').collect();
        if parts.len() < 3 {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Ошибка данных."), false)
                .await;
            return;
        }
        let action = parts[0];
        let qty_str = parts[1];
        let cid = parts[2];

        if !matches!(action, "buy" | "sell")
            || (qty_str != "all"
                && (qty_str.len() > 18 || qty_str.parse::<i64>().is_err_and(|_| true) || qty_str.parse::<i64>().unwrap_or(0) <= 0))
        {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Некорректные параметры сделки."), true)
                .await;
            return;
        }

        let coins = get_all_coins(state).await;
        let Some(coin) = coins.get(cid) else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Монета не найдена."), false)
                .await;
            return;
        };
        let Some(price) = coin
            .get("prices")
            .and_then(|v| v.as_array())
            .and_then(|a| a.last())
            .and_then(|v| v.as_f64())
        else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Курс временно недоступен."), true)
                .await;
            return;
        };
        if !price.is_finite() || price <= 0.0 {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Курс временно недоступен."), true)
                .await;
            return;
        }
        let ticker = coin.get("ticker").and_then(|v| v.as_str()).unwrap_or(cid);

        let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        let Ok(mut ud) = state
            .user_mgr
            .get_user_data_locked(eff_cid, user_id, None, None)
            .await
        else {
            return;
        };
        let mut port = ud
            .get("crypto_portfolio")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let balance = ud.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);

        let result_text = if action == "buy" {
            let amount = if qty_str == "all" {
                (balance as f64 / price).floor() as i64
            } else {
                qty_str.parse::<i64>().unwrap_or(0)
            };
            if amount <= 0 {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("❌ Недостаточно средств для покупки."), true)
                    .await;
                return;
            }
            let cost = (price * (amount as f64)).ceil() as i64;
            if balance < cost {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("❌ Недостаточно средств для покупки."), true)
                    .await;
                return;
            }
            ud["balance"] = json!(balance - cost);
            let cur = port.get(cid).and_then(|v| v.as_i64()).unwrap_or(0);
            port.insert(cid.to_string(), json!(cur + amount));
            format!("✅ Успешно куплено {amount} шт. {ticker}!")
        } else {
            let cur = port.get(cid).and_then(|v| v.as_i64()).unwrap_or(0);
            let amount = if qty_str == "all" {
                cur
            } else {
                qty_str.parse::<i64>().unwrap_or(0)
            };
            if amount <= 0 {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("❌ У вас нет этой монеты для продажи."), true)
                    .await;
                return;
            }
            if cur < amount {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("❌ Недостаточно монет в портфеле."), true)
                    .await;
                return;
            }
            let diseases =
                get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&ud))
                    .await;
            let mult = if diseases.iter().any(|d| d == "chancroid") {
                0.75
            } else {
                0.90
            };
            let profit = (price * (amount as f64) * mult) as i64;
            ud["balance"] = json!(balance + profit);
            let rem = cur - amount;
            if rem <= 0 {
                port.remove(cid);
            } else {
                port.insert(cid.to_string(), json!(rem));
            }
            format!("✅ Успешно продано {amount} шт. {ticker}!")
        };

        ud["crypto_portfolio"] = Value::Object(port);
        state.user_mgr.set_in_cache(eff_cid, user_id, ud).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        drop(_guard);
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

        let short: String = result_text.chars().take(200).collect();
        let _ = bot.answer_callback_query(&cb.id, Some(&short), false).await;
        send_or_update_coin_view(state, bot, cb, cid, "0", false).await;
        return;
    }

    if data == "crypto_portfolio" {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        let Ok(ud) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
            return;
        };
        let port = ud.get("crypto_portfolio").and_then(|v| v.as_object());
        let coins = get_all_coins(state).await;

        let mut text = String::from("💼 <b>ВАШ ПОРТФЕЛЬ</b>\n\n");
        let mut total = 0.0_f64;
        if port.is_none_or(|p| p.is_empty()) {
            text.push_str("<i>Ваш крипто-портфель пока пуст.</i>\n");
        } else if let Some(p_map) = port {
            for (cid, qty_val) in p_map {
                let qty = qty_val.as_i64().unwrap_or(0);
                if qty > 0 {
                    if let Some(c) = coins.get(cid) {
                        let last_p = c
                            .get("prices")
                            .and_then(|v| v.as_array())
                            .and_then(|a| a.last())
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0);
                        let val = (qty as f64) * last_p;
                        total += val;
                        let ticker = c.get("ticker").and_then(|v| v.as_str()).unwrap_or(cid);
                        text.push_str(&format!(
                            "▪️ <b>{ticker}</b>: {} шт. (≈ {} сыр.)\n",
                            fmt_dots(qty as f64),
                            fmt_dots(val)
                        ));
                    }
                }
            }
        }
        text.push_str(&format!(
            "\n💰 Общая стоимость портфеля: <b>{}</b> сыр.",
            fmt_dots(total)
        ));
        let kb = InlineKeyboardBuilder::new()
            .button("⬅️ Назад", "crypto_main")
            .as_markup();
        smart_edit(bot, cb, &text, kb).await;
        return;
    }

    if data == "crypto_create" {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        let text = "🪙 <b>ЛИСТИНГ НОВОЙ МОНЕТЫ</b>\n\n\
            Листинг на бирже теперь абсолютно <b>БЕСПЛАТЕН</b> (0 сыр)!\n\
            <i>Лимит: 1 человек может запустить максимум 2 свои монеты.</i>\n\n\
            <b>Как запустить монету:</b>\n\
            <code>/createcoin [ТИКЕР] [Название]</code>\n\
            <i>Пример: /createcoin DOGE Собачья Монета</i>\n\
            (Цена будет выдана случайно от 100 до 500 сыр)";
        let kb = InlineKeyboardBuilder::new()
            .button("⬅️ Назад", "crypto_main")
            .as_markup();
        smart_edit(bot, cb, text, kb).await;
    }
}

async fn send_or_update_coin_view(
    state: &AppState,
    bot: &BotClient,
    cb: &CallbackQuery,
    cid: &str,
    page: &str,
    answer_cb: bool,
) {
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let coins = get_all_coins(state).await;
    let Some(coin) = coins.get(cid) else {
        if answer_cb {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Монета не найдена или была удалена."), false)
                .await;
        }
        return;
    };

    let name = coin.get("name").and_then(|v| v.as_str()).unwrap_or(cid);
    let ticker = coin.get("ticker").and_then(|v| v.as_str()).unwrap_or(cid);
    let prices: Vec<f64> = coin
        .get("prices")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
        .unwrap_or_else(|| vec![100.0]);
    let curr = *prices.last().unwrap_or(&100.0);

    let chart_bytes = generate_single_chart_cached(state, name, ticker, &prices);
    let kb = InlineKeyboardBuilder::new()
        .button("Купить (Все) 📈", format!("cr_do_buy_all_{cid}"))
        .button("Купить (10 шт) 📈", format!("cr_do_buy_10_{cid}"))
        .button("Продать (Все) 📉", format!("cr_do_sell_all_{cid}"))
        .button("Продать (10 шт) 📉", format!("cr_do_sell_10_{cid}"))
        .button("🔄 Обновить график", format!("cr_view_{cid}_{page}"))
        .button("⬅️ Назад", format!("crypto_market_{page}"))
        .adjust_rows(&[2, 2, 1, 1])
        .as_markup();

    let caption = format!(
        "💰 <b>{name} ({ticker})</b>\n\nТекущий курс: <b>{}</b> сыр.\n<i>(Рынок обновляется раз в 10 минут)</i>",
        fmt_dots(curr)
    );

    let has_photo = msg
        .photo
        .as_ref()
        .and_then(|v| v.as_array())
        .is_some_and(|p| !p.is_empty());
    if has_photo {
        let res = bot
            .edit_message_media_photo(
                chat_id,
                msg.message_id,
                &format!("{cid}.png"),
                Bytes::from(chart_bytes),
                Some(&caption),
                Some(&kb),
            )
            .await;
        if answer_cb {
            let note = if res.is_ok() {
                "✅ График обновлен!"
            } else {
                "График актуален"
            };
            let _ = bot.answer_callback_query(&cb.id, Some(note), false).await;
        }
    } else {
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let _ = bot
            .send_photo(
                chat_id,
                &format!("{cid}.png"),
                Bytes::from(chart_bytes),
                Some(&caption),
                Some(&kb),
            )
            .await;
        if answer_cb {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
    }
}
