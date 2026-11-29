use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, InlineKeyboardMarkup,
    Message, SendMessageParams,
};
use rand::seq::SliceRandom;
use rand::Rng;
use serde_json::{json, Map, Value};
use tracing::error;

use crate::chart_render::render_stock_chart;
use crate::economy_utils::calculate_progressive_tax;
use crate::handlers::crypto::fmt_dots;
use crate::seasons::get_season_config;
use crate::state::AppState;

#[derive(Clone, Debug)]
pub struct CompanyInfo {
    pub name: String,
    pub ticker: String,
    pub desc: String,
}

pub fn base_companies() -> BTreeMap<String, CompanyInfo> {
    let mut map = BTreeMap::new();
    map.insert(
        "chzp".into(),
        CompanyInfo {
            name: "ГазСыр (CHZP)".into(),
            ticker: "CHZP".into(),
            desc: "Энергетический гигант сырной промышленности.".into(),
        },
    );
    map.insert(
        "smlk".into(),
        CompanyInfo {
            name: "SpaceMilk (SMLK)".into(),
            ticker: "SMLK".into(),
            desc: "Высокие технологии и доставка молока на Луну.".into(),
        },
    );
    map.insert(
        "ratt".into(),
        CompanyInfo {
            name: "RatTech (RATT)".into(),
            ticker: "RATT".into(),
            desc: "Оборонные технологии и производство ловушек.".into(),
        },
    );
    map.insert(
        "glds".into(),
        CompanyInfo {
            name: "Golden Syr (GLDS)".into(),
            ticker: "GLDS".into(),
            desc: "Крупнейший банк и хранилище золотых головок сыра.".into(),
        },
    );
    map
}

pub async fn get_stocks_db(state: &AppState) -> (Value, BTreeMap<String, CompanyInfo>) {
    let _guard = state.stocks_lock.lock().await;
    let cfg = get_season_config(&state.db, &state.cache).await;
    let mut all_companies = base_companies();
    if let Some(seasonal) = cfg
        .get("strings")
        .and_then(|s| s.get("stocks"))
        .and_then(|s| s.as_object())
    {
        for (cid, info) in seasonal {
            let name = info
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or(cid)
                .to_string();
            let ticker = info
                .get("ticker")
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
                .unwrap_or_else(|| cid.to_uppercase());
            let desc = info
                .get("desc")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            all_companies.insert(cid.clone(), CompanyInfo { name, ticker, desc });
        }
    }

    if let Ok(Some(mut data)) = state.db.get_doc("bot_settings/stocks").await {
        let mut changed = false;
        let mut prices = data
            .get("prices")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        {
            let mut rng = rand::thread_rng();
            for cid in all_companies.keys() {
                if !prices.contains_key(cid) {
                    prices.insert(cid.clone(), json!([rng.gen_range(1000..=5000)]));
                    changed = true;
                }
            }
        }
        data["prices"] = Value::Object(prices);
        if changed {
            let _ = state.db.set_doc("bot_settings/stocks", data.clone(), true).await;
        }
        return (data, all_companies);
    }

    let mut prices = Map::new();
    {
        let mut rng = rand::thread_rng();
        for cid in all_companies.keys() {
            prices.insert(cid.clone(), json!([rng.gen_range(1000..=5000)]));
        }
    }
    let data = json!({
        "last_update": now_secs() as i64,
        "prices": prices,
        "news": "Рынок стабилен."
    });
    let _ = state.db.set_doc("bot_settings/stocks", data.clone(), false).await;
    (data, all_companies)
}

pub async fn update_stocks_task(state: Arc<AppState>) {
    loop {
        tokio::time::sleep(Duration::from_secs(600)).await;
        let _guard = state.stocks_lock.lock().await;
        let cfg = get_season_config(&state.db, &state.cache).await;
        let mut all_companies = base_companies();
        if let Some(seasonal) = cfg
            .get("strings")
            .and_then(|s| s.get("stocks"))
            .and_then(|s| s.as_object())
        {
            for (cid, info) in seasonal {
                let name = info.get("name").and_then(|v| v.as_str()).unwrap_or(cid).to_string();
                let ticker = info
                    .get("ticker")
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| cid.to_uppercase());
                let desc = info.get("desc").and_then(|v| v.as_str()).unwrap_or("").to_string();
                all_companies.insert(cid.clone(), CompanyInfo { name, ticker, desc });
            }
        }

        let existing = state
            .db
            .get_doc("bot_settings/stocks")
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| json!({}));
        let mut prices = existing
            .get("prices")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();

        let keys: Vec<String> = all_companies.keys().cloned().collect();
        let (new_news, target_ticker, impact) = {
            let mut rng = rand::thread_rng();
            for cid in &keys {
                if !prices.contains_key(cid) {
                    prices.insert(cid.clone(), json!([rng.gen_range(1000..=5000)]));
                }
            }
            if rng.gen::<f64>() < 0.2 {
                let cid = keys.choose(&mut rng).cloned().unwrap_or_else(|| "chzp".into());
                let ticker = all_companies
                    .get(&cid)
                    .map(|c| c.ticker.clone())
                    .unwrap_or_else(|| cid.to_uppercase());
                if rng.gen_bool(0.5) {
                    let imp = rng.gen_range(1.10..=1.25);
                    (
                        format!("🚀 ПОЗИТИВ: Акции {ticker} взлетели на фоне отличного отчета!"),
                        Some(ticker),
                        imp,
                    )
                } else {
                    let imp = rng.gen_range(0.75..=0.90);
                    (
                        format!("📉 НЕГАТИВ: Инвесторы избавляются от {ticker} после скандала!"),
                        Some(ticker),
                        imp,
                    )
                }
            } else {
                ("На рынке без существенных изменений.".to_string(), None, 1.0)
            }
        };

        {
            let mut rng = rand::thread_rng();
            for (cid, info) in &all_companies {
                let mut hist: Vec<f64> = prices
                    .get(cid)
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                    .unwrap_or_else(|| vec![1000.0]);
                let last = *hist.last().unwrap_or(&1000.0);
                let mut change = rng.gen_range(0.97..=1.03);
                if impact != 1.0 && target_ticker.as_deref() == Some(info.ticker.as_str()) {
                    change *= impact;
                }
                let new_p = ((last * change) as i64).max(100) as f64;
                hist.push(new_p);
                if hist.len() > 30 {
                    hist.remove(0);
                }
                prices.insert(cid.clone(), json!(hist));
            }
        }

        if let Err(e) = state
            .db
            .set_doc(
                "bot_settings/stocks",
                json!({
                    "prices": prices,
                    "last_update": now_secs() as i64,
                    "news": new_news
                }),
                true,
            )
            .await
        {
            error!("Error updating stocks task: {e}");
        }
    }
}

fn build_stocks_main(
    data: &Value,
    companies: &BTreeMap<String, CompanyInfo>,
) -> (String, InlineKeyboardMarkup) {
    let prices = data.get("prices").and_then(|v| v.as_object());
    let news = data
        .get("news")
        .and_then(|v| v.as_str())
        .unwrap_or("Нет новостей.");

    let mut text = format!("🏦 <b>ФОНДОВАЯ БИРЖА</b>\n\n📢 <b>Новости:</b> {news}\n\n");
    let mut builder = InlineKeyboardBuilder::new();
    for (cid, info) in companies {
        let hist: Vec<f64> = prices
            .and_then(|m| m.get(cid))
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
            .unwrap_or_else(|| vec![1000.0]);
        let curr = *hist.last().unwrap_or(&1000.0);
        let prev = if hist.len() > 1 {
            hist[hist.len() - 2]
        } else {
            curr
        };
        let emoji = if curr >= prev { "📈" } else { "📉" };
        text.push_str(&format!("• <b>{}</b>: {} сыр. {emoji}\n", info.ticker, fmt_dots(curr)));
        builder = builder.button(
            format!("{} | {}", info.ticker, fmt_dots(curr)),
            format!("stk_view_{cid}"),
        );
    }
    builder = builder.button("💼 Мой портфель", "stk_portfolio");
    (text, builder.adjust(1).as_markup())
}

fn generate_stock_chart_cached(state: &AppState, name: &str, ticker: &str, prices: &[f64]) -> Vec<u8> {
    let key = format!("stock_chart_{ticker}_{prices:?}");
    if let Some(val) = state.cache.get(&key) {
        if let Some(b64) = val.as_str() {
            if let Ok(bytes) = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64) {
                return bytes;
            }
        }
    }
    let bytes = render_stock_chart(name, ticker, prices).unwrap_or_default();
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
    state.cache.set(&key, json!(b64), Some(600.0));
    bytes
}

pub async fn cmd_stocks(state: &AppState, bot: &BotClient, message: &Message) {
    let (data, companies) = get_stocks_db(state).await;
    let (text, kb) = build_stocks_main(&data, &companies);
    let _ = bot
        .send_message(SendMessageParams::new(message.chat.id, text).markup(Some(kb)))
        .await;
}

pub async fn handle_stocks_callback(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    if data_str == "stk_main" {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        let (data, companies) = get_stocks_db(state).await;
        let (text, kb) = build_stocks_main(&data, &companies);
        let has_photo = msg
            .photo
            .as_ref()
            .and_then(|v| v.as_array())
            .is_some_and(|p| !p.is_empty());
        if has_photo {
            let _ = bot.delete_message(chat_id, msg.message_id).await;
            let _ = bot
                .send_message(SendMessageParams::new(chat_id, text).markup(Some(kb)))
                .await;
        } else {
            let _ = bot
                .edit_message_text(
                    EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(kb)),
                )
                .await;
        }
        return;
    }

    if let Some(cid) = data_str.strip_prefix("stk_view_") {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        send_stock_view(state, bot, chat_id, msg, cid).await;
        return;
    }

    if let Some(rest) = data_str.strip_prefix("stk_buy_") {
        let parts: Vec<&str> = rest.splitn(2, '_').collect();
        if parts.len() < 2 {
            return;
        }
        let qty = parts[0].parse::<i64>().unwrap_or(1).clamp(1, 100_000_000);
        let cid = parts[1];

        let (data, companies) = get_stocks_db(state).await;
        let Some(comp) = companies.get(cid) else { return };
        let price = data
            .get("prices")
            .and_then(|v| v.get(cid))
            .and_then(|v| v.as_array())
            .and_then(|a| a.last())
            .and_then(|v| v.as_f64())
            .unwrap_or(1000.0);
        if !price.is_finite() || price <= 0.0 {
            return;
        }

        let base_tax = state.tax_cache.get_global_tax(&state.db).await;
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
        if ud.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
            drop(_guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("🚫 Вы заблокированы."), true)
                .await;
            return;
        }
        let balance = ud.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        let neg_lvl = ud
            .get("skills")
            .and_then(|s| s.get("negotiation"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let pet_id = ud.get("pet").and_then(|p| p.get("id")).and_then(|v| v.as_str());
        let tax_rate = calculate_progressive_tax(&state.cache, balance, base_tax, neg_lvl, pet_id);

        let total_cost_f = (price * (qty as f64)) * (1.0 + (tax_rate as f64) / 100.0);
        if !total_cost_f.is_finite() || total_cost_f > (i64::MAX as f64) {
            drop(_guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Слишком большая сумма покупки."), true)
                .await;
            return;
        }
        let total_cost = (total_cost_f as i64).max(1);
        if balance < total_cost {
            drop(_guard);
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some(&format!(
                        "❌ Недостаточно сыра! Нужно {} (с учетом налога {tax_rate}%).",
                        fmt_dots(total_cost as f64)
                    )),
                    true,
                )
                .await;
            return;
        }
        ud["balance"] = json!(balance - total_cost);
        let mut port = ud
            .get("stocks_portfolio")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let prev_q = port.get(cid).and_then(|v| v.as_i64()).unwrap_or(0);
        let Some(new_q) = prev_q.checked_add(qty) else {
            drop(_guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Достигнут максимум акций."), true)
                .await;
            return;
        };
        port.insert(cid.to_string(), json!(new_q));
        ud["stocks_portfolio"] = Value::Object(port);
        state.user_mgr.set_in_cache(eff_cid, user_id, ud).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        drop(_guard);
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some(&format!("✅ Куплено {qty} акций {}!", comp.ticker)),
                false,
            )
            .await;
        send_stock_view(state, bot, chat_id, msg, cid).await;
        return;
    }

    if let Some(rest) = data_str.strip_prefix("stk_sell_") {
        let parts: Vec<&str> = rest.splitn(2, '_').collect();
        if parts.len() < 2 {
            return;
        }
        let qty_str = parts[0];
        let cid = parts[1];

        let (data, _companies) = get_stocks_db(state).await;
        let price = data
            .get("prices")
            .and_then(|v| v.get(cid))
            .and_then(|v| v.as_array())
            .and_then(|a| a.last())
            .and_then(|v| v.as_f64())
            .unwrap_or(1000.0);
        let base_tax = state.tax_cache.get_global_tax(&state.db).await;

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
        if ud.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
            drop(_guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("🚫 Вы заблокированы."), true)
                .await;
            return;
        }
        let mut port = ud
            .get("stocks_portfolio")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let cur_q = port.get(cid).and_then(|v| v.as_i64()).unwrap_or(0);
        if cur_q <= 0 {
            drop(_guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ У вас нет акций этой компании."), true)
                .await;
            return;
        }
        let qty = if qty_str == "all" {
            cur_q
        } else {
            qty_str.parse::<i64>().unwrap_or(1).clamp(1, 100_000_000)
        };
        if cur_q < qty {
            drop(_guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Недостаточно акций для продажи."), true)
                .await;
            return;
        }

        let balance = ud.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        let neg_lvl = ud
            .get("skills")
            .and_then(|s| s.get("negotiation"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let pet_id = ud.get("pet").and_then(|p| p.get("id")).and_then(|v| v.as_str());
        let tax_rate = calculate_progressive_tax(&state.cache, balance, base_tax, neg_lvl, pet_id);
        let total_tax = (5 + tax_rate).min(95);
        let profit = ((price * (qty as f64)) * (1.0 - (total_tax as f64) / 100.0)) as i64;

        let rem = cur_q - qty;
        if rem <= 0 {
            port.remove(cid);
        } else {
            port.insert(cid.to_string(), json!(rem));
        }
        ud["balance"] = json!(balance.saturating_add(profit));
        ud["stocks_portfolio"] = Value::Object(port);
        state.user_mgr.set_in_cache(eff_cid, user_id, ud).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        drop(_guard);
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some(&format!(
                    "✅ Продано {qty} акций! Вы получили {} сыр (налог {total_tax}%).",
                    fmt_dots(profit as f64)
                )),
                false,
            )
            .await;
        send_stock_view(state, bot, chat_id, msg, cid).await;
        return;
    }

    if data_str == "stk_portfolio" {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        let Ok(ud) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
            return;
        };
        let port = ud.get("stocks_portfolio").and_then(|v| v.as_object());
        let (data, companies) = get_stocks_db(state).await;
        let prices = data.get("prices").and_then(|v| v.as_object());

        let mut text = String::from("💼 <b>ВАШ ИНВЕСТИЦИОННЫЙ ПОРТФЕЛЬ</b>\n\n");
        let mut total_value = 0.0_f64;
        if port.is_none_or(|p| p.is_empty()) {
            text.push_str("<i>Вы пока не владеете акциями.</i>");
        } else if let Some(p_map) = port {
            for (cid, qty_val) in p_map {
                let qty = qty_val.as_i64().unwrap_or(0);
                if qty > 0 {
                    if let Some(comp) = companies.get(cid) {
                        let curr_p = prices
                            .and_then(|m| m.get(cid))
                            .and_then(|v| v.as_array())
                            .and_then(|a| a.last())
                            .and_then(|v| v.as_f64())
                            .unwrap_or(1000.0);
                        let val = (qty as f64) * curr_p;
                        total_value += val;
                        text.push_str(&format!(
                            "▪️ <b>{}</b>: {qty} шт. (≈ {} сыр.)\n",
                            comp.ticker,
                            fmt_dots(val)
                        ));
                    }
                }
            }
        }
        text.push_str(&format!(
            "\n💰 Оценка активов: <b>{}</b> сыр.",
            fmt_dots(total_value)
        ));
        let kb = InlineKeyboardBuilder::new()
            .button("⬅️ Назад", "stk_main")
            .as_markup();
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(kb)),
            )
            .await;
    }
}

async fn send_stock_view(
    state: &AppState,
    bot: &BotClient,
    chat_id: i64,
    msg: &kazik_tg::Message,
    cid: &str,
) {
    let (data, companies) = get_stocks_db(state).await;
    let Some(comp) = companies.get(cid) else { return };
    let prices: Vec<f64> = data
        .get("prices")
        .and_then(|v| v.get(cid))
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
        .unwrap_or_else(|| vec![1000.0]);
    let curr = *prices.last().unwrap_or(&1000.0);
    let chart_bytes = generate_stock_chart_cached(state, &comp.name, &comp.ticker, &prices);

    let text = format!(
        "📊 <b>{}</b>\n\n📝 {}\n💰 Текущая цена: <b>{}</b> сыр.\n\n<i>Графики обновляются раз в 10 минут.</i>",
        comp.name,
        comp.desc,
        fmt_dots(curr)
    );
    let kb = InlineKeyboardBuilder::new()
        .button("Купить (1 шт) 🟢", format!("stk_buy_1_{cid}"))
        .button("Купить (10 шт) 🟢", format!("stk_buy_10_{cid}"))
        .button("Продать (1 шт) 🔴", format!("stk_sell_1_{cid}"))
        .button("Продать всё 🔴", format!("stk_sell_all_{cid}"))
        .button("⬅️ Назад", "stk_main")
        .adjust_rows(&[2, 2, 1])
        .as_markup();

    let has_photo = msg
        .photo
        .as_ref()
        .and_then(|v| v.as_array())
        .is_some_and(|p| !p.is_empty());
    if has_photo {
        let _ = bot
            .edit_message_media_photo(
                chat_id,
                msg.message_id,
                &format!("{cid}.png"),
                Bytes::from(chart_bytes),
                Some(&text),
                Some(&kb),
            )
            .await;
    } else {
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let _ = bot
            .send_photo(
                chat_id,
                &format!("{cid}.png"),
                Bytes::from(chart_bytes),
                Some(&text),
                Some(&kb),
            )
            .await;
    }
}
