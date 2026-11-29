use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, InlineKeyboardButton,
    InlineKeyboardMarkup, Message, SendMessageParams,
};
use serde_json::{json, Value};

use crate::diseases::get_active_diseases;
use crate::economy_utils::{calculate_biz_markup, calculate_progressive_tax};
use crate::seasons::{get_glitch_text, get_season_string};
use crate::shop_catalog::{
    category_name, find_item, ItemAction, ShopItem, CONFIRM_THRESHOLD, ITEMS, SELL_RATIO,
};
use crate::state::AppState;

fn has_overdue_debt(debts: Option<&Value>) -> bool {
    let Some(map) = debts.and_then(|v| v.as_object()) else {
        return false;
    };
    let now = now_secs();
    for (k, v) in map {
        if !k.starts_with("bank_") {
            continue;
        }
        let amt = v.as_f64().unwrap_or(0.0);
        if amt <= 0.0 {
            continue;
        }
        let parts: Vec<&str> = k.split('_').collect();
        if parts.len() < 3 {
            continue;
        }
        if let Ok(due) = parts[2].parse::<f64>() {
            if now > due {
                return true;
            }
        }
    }
    false
}

fn calc_user_tax(state: &AppState, data: &Value, base_tax: i64) -> i64 {
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let neg = data
        .get("skills")
        .and_then(|s| s.get("negotiation"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let pet_id = data
        .get("pet")
        .and_then(|p| p.get("id"))
        .and_then(|v| v.as_str());
    calculate_progressive_tax(&state.cache, balance, base_tax, neg, pet_id)
}

fn calc_final_price(item: &ShopItem, balance: i64, tax_rate: i64) -> i64 {
    let price = item.price as f64;
    let mut markup = price * (tax_rate as f64 / 100.0);
    if item.cat == "biz" {
        let biz_pct = calculate_biz_markup(balance);
        markup += price * (biz_pct as f64 / 100.0);
    }
    (price + markup) as i64
}

async fn main_shop_kb(
    state: &AppState,
    prestige_level: i64,
    user_id: i64,
) -> InlineKeyboardMarkup {
    let biz_label = get_season_string(&state.db, &state.cache, "shop_biz", "🏢 Бизнесы").await;
    let cars_label = get_season_string(&state.db, &state.cache, "shop_cars", "🚗 Машины").await;
    let uid_s = format!("_{user_id}");

    let mut rows = vec![
        vec![
            InlineKeyboardButton {
                text: biz_label,
                callback_data: Some(format!("shop_cat_biz{uid_s}")),
                url: None,
                web_app: None,
            },
            InlineKeyboardButton {
                text: cars_label,
                callback_data: Some(format!("shop_cat_cars{uid_s}")),
                url: None,
                web_app: None,
            },
        ],
        vec![
            InlineKeyboardButton {
                text: "💎 Прочее".to_string(),
                callback_data: Some(format!("shop_cat_other{uid_s}")),
                url: None,
                web_app: None,
            },
            InlineKeyboardButton {
                text: "📼 Хоррор VHS".to_string(),
                callback_data: Some(format!("shop_cat_analog{uid_s}")),
                url: None,
                web_app: None,
            },
        ],
    ];
    let mut last_row = Vec::new();
    if prestige_level >= 1 {
        last_row.push(InlineKeyboardButton {
            text: "🌟 Магазин Престижа".to_string(),
            callback_data: Some(format!("shop_cat_prestige{uid_s}")),
            url: None,
            web_app: None,
        });
    }
    last_row.push(InlineKeyboardButton {
        text: "🎒 Мой инвентарь".to_string(),
        callback_data: Some(format!("shop_to_inv{uid_s}")),
        url: None,
        web_app: None,
    });
    rows.push(last_row);
    InlineKeyboardMarkup {
        inline_keyboard: rows,
    }
}

fn category_kb(
    state: &AppState,
    category: &str,
    data: &Value,
    base_tax: i64,
    mut page: usize,
    user_id: i64,
) -> InlineKeyboardMarkup {
    let tax_rate = calc_user_tax(state, data, base_tax);
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);

    let cat_items: Vec<&ShopItem> = ITEMS.iter().filter(|i| i.cat == category).collect();
    let per_page = 5_usize;
    let total_pages = cat_items.len().div_ceil(per_page).max(1);
    if page >= total_pages {
        page = total_pages - 1;
    }

    let start = page * per_page;
    let end = (start + per_page).min(cat_items.len());

    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    for item in &cat_items[start..end] {
        let final_price = calc_final_price(item, balance, tax_rate);
        rows.push(vec![InlineKeyboardButton {
            text: format!("{} — {} сыр.", item.name, final_price),
            callback_data: Some(format!("buy_{}_{}_{}", item.id, page, user_id)),
            url: None,
            web_app: None,
        }]);
    }

    let mut nav = Vec::new();
    if page > 0 {
        nav.push(InlineKeyboardButton {
            text: "⬅️ Пред.".to_string(),
            callback_data: Some(format!("shop_cat_{}_{}_{}", category, page - 1, user_id)),
            url: None,
            web_app: None,
        });
    }
    if total_pages > 1 {
        nav.push(InlineKeyboardButton {
            text: format!("[ {} / {} ]", page + 1, total_pages),
            callback_data: Some("none".to_string()),
            url: None,
            web_app: None,
        });
    }
    if page + 1 < total_pages {
        nav.push(InlineKeyboardButton {
            text: "След. ➡️".to_string(),
            callback_data: Some(format!("shop_cat_{}_{}_{}", category, page + 1, user_id)),
            url: None,
            web_app: None,
        });
    }
    if !nav.is_empty() {
        rows.push(nav);
    }

    rows.push(vec![InlineKeyboardButton {
        text: "⬅️ Назад".to_string(),
        callback_data: Some(format!("shop_main_{user_id}")),
        url: None,
        web_app: None,
    }]);

    InlineKeyboardMarkup {
        inline_keyboard: rows,
    }
}

async fn render_main_shop(
    state: &AppState,
    bot: &BotClient,
    chat_id: i64,
    edit_msg_id: Option<i64>,
    data: &Value,
    user_id: i64,
) {
    let base_tax = state.tax_cache.get_global_tax(&state.db).await;
    let tax_rate = calc_user_tax(state, data, base_tax);
    let debts_warning = if has_overdue_debt(data.get("debts")) {
        "\n\n⚠️ <b>ВНИМАНИЕ: На вас наложен арест за просроченный долг! Вы не можете покупать новые вещи, но можете продать старые для погашения долга.</b>"
    } else {
        ""
    };

    let raw_title = get_season_string(&state.db, &state.cache, "shop", "🛒 Магазин Сыроежек").await;
    let shop_title = get_glitch_text(&state.db, &state.cache, &raw_title).await;
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let prestige_level = data
        .get("prestige_level")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    let text = format!(
        "<b>{shop_title}</b>\n\n\
         Твой баланс: <b>{balance}</b> сыр.\n\
         📈 Твоя наценка (Налог на роскошь): <b>{tax_rate}%</b>{debts_warning}\n\
         Выберите категорию товаров:"
    );
    let kb = main_shop_kb(state, prestige_level, user_id).await;
    if let Some(mid) = edit_msg_id {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(chat_id, mid, text).markup(Some(kb)))
            .await;
    } else {
        let _ = bot
            .send_message(SendMessageParams::new(chat_id, text).markup(Some(kb)))
            .await;
    }
}

async fn render_category(
    state: &AppState,
    bot: &BotClient,
    chat_id: i64,
    message_id: i64,
    data: &Value,
    category: &str,
    page: usize,
    user_id: i64,
) {
    let base_tax = state.tax_cache.get_global_tax(&state.db).await;
    let cat_name = category_name(category);
    let text = format!(
        "📂 <b>Категория: {cat_name}</b>\n\n\
         Выбери товар для покупки (цены указаны с учётом твоего налога):"
    );
    let kb = category_kb(state, category, data, base_tax, page, user_id);
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, message_id, text).markup(Some(kb)))
        .await;
}

pub async fn cmd_shop(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user.id, None, None)
        .await
    else {
        return;
    };
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }
    let sick =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user.id, Some(&data))
            .await;
    if sick.iter().any(|d| d == "ureaplasmosis") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Уреаплазмоз</b>: Продавцы боятся заразиться и не пускают вас в магазин!",
            )
            .await;
        return;
    }
    render_main_shop(state, bot, chat_id, None, &data, user.id).await;
}

fn parse_cat_payload(raw: &str) -> (&str, usize, Option<i64>) {
    let parts: Vec<&str> = raw.split('_').collect();
    if parts.len() >= 3 {
        if let (Ok(uid), Ok(page)) = (
            parts[parts.len() - 1].parse::<i64>(),
            parts[parts.len() - 2].parse::<usize>(),
        ) {
            let cat_end = raw.len()
                - parts[parts.len() - 1].len()
                - parts[parts.len() - 2].len()
                - 2;
            return (&raw[..cat_end], page, Some(uid));
        }
    }
    if parts.len() >= 2 {
        if let Ok(last_num) = parts[parts.len() - 1].parse::<i64>() {
            let prefix_end = raw.len() - parts[parts.len() - 1].len() - 1;
            if last_num > 1000 {
                return (&raw[..prefix_end], 0, Some(last_num));
            }
            return (&raw[..prefix_end], last_num.max(0) as usize, None);
        }
    }
    (raw, 0, None)
}

fn parse_item_page_owner(raw: &str) -> (&str, usize, Option<i64>) {
    let parts: Vec<&str> = raw.split('_').collect();
    if parts.len() >= 3 {
        if let (Ok(uid), Ok(page)) = (
            parts[parts.len() - 1].parse::<i64>(),
            parts[parts.len() - 2].parse::<usize>(),
        ) {
            let end = raw.len()
                - parts[parts.len() - 1].len()
                - parts[parts.len() - 2].len()
                - 2;
            return (&raw[..end], page, Some(uid));
        }
    }
    if parts.len() >= 2 {
        if let Ok(page) = parts[parts.len() - 1].parse::<usize>() {
            let end = raw.len() - parts[parts.len() - 1].len() - 1;
            return (&raw[..end], page, None);
        }
    }
    (raw, 0, None)
}

pub async fn handle_shop_callback(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let cb_data = cb.data.as_deref().unwrap_or("");
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    if cb_data.starts_with("shop_main") {
        if let Some(last) = cb_data.split('_').next_back() {
            if let Ok(oid) = last.parse::<i64>() {
                if oid != user_id {
                    let _ = bot
                        .answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню магазина!"), true)
                        .await;
                    return;
                }
            }
        }
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        if let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await {
            render_main_shop(state, bot, chat_id, Some(msg.message_id), &data, user_id).await;
        }
        return;
    }

    if cb_data.starts_with("shop_to_inv") {
        if let Some(last) = cb_data.split('_').next_back() {
            if let Ok(oid) = last.parse::<i64>() {
                if oid != user_id {
                    let _ = bot
                        .answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню магазина!"), true)
                        .await;
                    return;
                }
            }
        }
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("🎒 Для управления имуществом, продажи и улучшения бизнесов введи команду /inv !"),
                true,
            )
            .await;
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("shop_cat_") {
        let (category, page, owner) = parse_cat_payload(raw);
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню магазина!"), true)
                .await;
            return;
        }
        if category_name(category) == "?" {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        }
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        if let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await {
            render_category(
                state,
                bot,
                chat_id,
                msg.message_id,
                &data,
                category,
                page,
                user_id,
            )
            .await;
        }
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("buy_conf_") {
        let (item_id, page, owner) = parse_item_page_owner(raw);
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню магазина!"), true)
                .await;
            return;
        }
        process_buy(state, bot, cb, item_id, page, true).await;
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("buy_") {
        let (item_id, page, owner) = parse_item_page_owner(raw);
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню магазина!"), true)
                .await;
            return;
        }
        process_buy(state, bot, cb, item_id, page, false).await;
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("shop_sell_menu") {
        if let Some(oid_str) = raw.strip_prefix('_') {
            if let Ok(oid) = oid_str.parse::<i64>() {
                if oid != user_id {
                    let _ = bot
                        .answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню магазина!"), true)
                        .await;
                    return;
                }
            }
        }
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        if let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await {
            render_sell_menu(bot, chat_id, msg.message_id, &data, user_id).await;
        }
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("sell_ask_") {
        let (item_id, owner) = parse_owner_suffix(raw);
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню магазина!"), true)
                .await;
            return;
        }
        ask_sell_confirm(state, bot, cb, item_id).await;
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("sell_confirm_") {
        process_sell_confirm(state, bot, cb, raw).await;
    }
}

fn parse_owner_suffix(raw: &str) -> (&str, Option<i64>) {
    if let Some((left, right)) = raw.rsplit_once('_') {
        if let Ok(uid) = right.parse::<i64>() {
            return (left, Some(uid));
        }
    }
    (raw, None)
}

async fn process_buy(
    state: &AppState,
    bot: &BotClient,
    cb: &CallbackQuery,
    item_id: &str,
    page: usize,
    confirmed: bool,
) {
    let Some(item) = find_item(item_id) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Товар не найден."), true)
            .await;
        return;
    };
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot.answer_callback_query(&cb.id, Some("Вы забанены."), true).await;
        return;
    }
    if has_overdue_debt(data.get("debts")) {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("❌ У вас просроченный долг! Покупки запрещены."),
                true,
            )
            .await;
        return;
    }
    let user_prestige = data
        .get("prestige_level")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if item.req_prestige > user_prestige {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some(&format!("❌ Этот товар доступен только с Престижа {}!", item.req_prestige)),
                true,
            )
            .await;
        return;
    }

    let base_tax = state.tax_cache.get_global_tax(&state.db).await;
    let tax_rate = calc_user_tax(state, &data, base_tax);
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let final_price = calc_final_price(item, balance, tax_rate);

    if balance < final_price {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some(&format!("Недостаточно денег! Твоя цена: {final_price} сыр.")),
                true,
            )
            .await;
        return;
    }

    let inv = data.get("inventory").and_then(|v| v.as_object());
    if matches!(item.cat, "biz" | "cars" | "prestige") {
        let owned = inv
            .and_then(|m| m.get(item_id))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if owned >= 5 {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some("Ты не можешь иметь больше 5 штук одного товара!"),
                    true,
                )
                .await;
            return;
        }
    }

    let limit = if data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) {
        9
    } else {
        7
    };
    if item.cat == "biz" || matches!(item.action, ItemAction::Business) {
        let biz_count: i64 = inv
            .map(|m| {
                m.iter()
                    .filter(|(k, _)| {
                        find_item(k).is_some_and(|i| i.cat == "biz" || matches!(i.action, ItemAction::Business))
                    })
                    .map(|(_, v)| v.as_i64().unwrap_or(0))
                    .sum()
            })
            .unwrap_or(0);
        if biz_count >= limit {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some(&format!("Лимит бизнесов ({limit}) достигнут!")),
                    true,
                )
                .await;
            return;
        }
    }
    if item.cat == "cars" || matches!(item.action, ItemAction::Car) {
        let car_count: i64 = inv
            .map(|m| {
                m.iter()
                    .filter(|(k, _)| {
                        find_item(k).is_some_and(|i| i.cat == "cars" || matches!(i.action, ItemAction::Car))
                    })
                    .map(|(_, v)| v.as_i64().unwrap_or(0))
                    .sum()
            })
            .unwrap_or(0);
        if car_count >= limit {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some(&format!("Лимит машин ({limit}) достигнут!")),
                    true,
                )
                .await;
            return;
        }
    }

    if final_price > CONFIRM_THRESHOLD && !confirmed {
        let kb = InlineKeyboardBuilder::new()
            .button("✅ Да, купить", format!("buy_conf_{}_{}_{}", item_id, page, user_id))
            .button("❌ Отмена", format!("shop_cat_{}_{}_{}", item.cat, page, user_id))
            .adjust(1)
            .as_markup();
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    format!(
                        "❓ Вы уверены, что хотите купить <b>{}</b> за <b>{final_price}</b> сыр.?",
                        item.name
                    ),
                )
                .markup(Some(kb)),
            )
            .await;
        return;
    }

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let sick_now =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, eff_cid, user_id, None)
            .await;
    if sick_now.iter().any(|d| d == "ureaplasmosis") {
        let _ = bot
            .answer_callback_query(&cb.id, Some("🦠 Уреаплазмоз: вход в магазин запрещён!"), true)
            .await;
        return;
    }

    let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
    let _guard = lock.lock().await;

    let Ok(mut fresh) = state
        .user_mgr
        .get_user_data_locked(eff_cid, user_id, None, None)
        .await
    else {
        return;
    };
    if fresh.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot.answer_callback_query(&cb.id, Some("Вы забанены."), true).await;
        return;
    }
    if has_overdue_debt(fresh.get("debts")) {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("❌ У вас просроченный долг! Покупки запрещены."),
                true,
            )
            .await;
        return;
    }
    if item_id == "вип" && fresh.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("💎 У вас уже активен VIP-статус!"), true)
            .await;
        return;
    }
    let fresh_tax = calc_user_tax(state, &fresh, base_tax);
    let bal = fresh.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let final_price = calc_final_price(item, bal, fresh_tax);
    if bal < final_price {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ошибка: Недостаточно денег"), true)
            .await;
        return;
    }
    let fresh_inv = fresh.get("inventory").and_then(|v| v.as_object());
    if matches!(item.cat, "biz" | "cars" | "prestige") {
        let owned = fresh_inv
            .and_then(|m| m.get(item_id))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if owned >= 5 {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some("Ты не можешь иметь больше 5 штук одного товара!"),
                    true,
                )
                .await;
            return;
        }
    }
    let fresh_limit = if fresh.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) {
        9
    } else {
        7
    };
    if matches!(item.action, ItemAction::Business) {
        let bcnt: i64 = fresh_inv
            .map(|m| {
                m.iter()
                    .filter(|(k, _)| find_item(k).is_some_and(|i| matches!(i.action, ItemAction::Business)))
                    .map(|(_, v)| v.as_i64().unwrap_or(0))
                    .sum()
            })
            .unwrap_or(0);
        if bcnt >= fresh_limit {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some(&format!("Лимит бизнесов ({fresh_limit}) достигнут!")),
                    true,
                )
                .await;
            return;
        }
    }
    if matches!(item.action, ItemAction::Car) {
        let ccnt: i64 = fresh_inv
            .map(|m| {
                m.iter()
                    .filter(|(k, _)| find_item(k).is_some_and(|i| matches!(i.action, ItemAction::Car)))
                    .map(|(_, v)| v.as_i64().unwrap_or(0))
                    .sum()
            })
            .unwrap_or(0);
        if ccnt >= fresh_limit {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some(&format!("Лимит машин ({fresh_limit}) достигнут!")),
                    true,
                )
                .await;
            return;
        }
    }

    fresh["balance"] = json!(bal - final_price);
    if item_id == "вип" {
        fresh["is_vip"] = json!(true);
    } else {
        let mut inv_map = fresh
            .get("inventory")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let prev = inv_map.get(item_id).and_then(|v| v.as_i64()).unwrap_or(0);
        inv_map.insert(item_id.to_string(), json!(prev + 1));
        fresh["inventory"] = Value::Object(inv_map);
        if matches!(item.action, ItemAction::Business) {
            let mut biz_lvls = fresh
                .get("biz_levels")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            if !biz_lvls.contains_key(item_id) {
                biz_lvls.insert(item_id.to_string(), json!(1));
                fresh["biz_levels"] = Value::Object(biz_lvls);
            }
        }
    }

    state.user_mgr.set_in_cache(eff_cid, user_id, fresh.clone()).await;
    state.user_mgr.mark_dirty(eff_cid, user_id);
    drop(_guard);
    let _ = state
        .user_mgr
        .flush_user_cache_immediately(eff_cid, user_id)
        .await;

    let _ = bot
        .answer_callback_query(&cb.id, Some(&format!("Куплено: {}!", item.name)), true)
        .await;

    render_category(
        state,
        bot,
        chat_id,
        msg.message_id,
        &fresh,
        item.cat,
        page,
        user_id,
    )
    .await;
}

async fn render_sell_menu(
    bot: &BotClient,
    chat_id: i64,
    message_id: i64,
    data: &Value,
    user_id: i64,
) {
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let uid_s = format!("_{user_id}");
    if let Some(inv) = data.get("inventory").and_then(|v| v.as_object()) {
        for (item_id, cnt_val) in inv {
            if item_id == "вип" {
                continue;
            }
            let cnt = cnt_val.as_i64().unwrap_or(0);
            if cnt <= 0 {
                continue;
            }
            let Some(item) = find_item(item_id) else {
                continue;
            };
            let sell_price = (item.price as f64 * SELL_RATIO) as i64;
            let qty_str = if cnt > 1 {
                format!(" ({cnt} шт)")
            } else {
                String::new()
            };
            rows.push(vec![InlineKeyboardButton {
                text: format!("Продать: {}{} — {} сыр.", item.name, qty_str, sell_price),
                callback_data: Some(format!("sell_ask_{item_id}{uid_s}")),
                url: None,
                web_app: None,
            }]);
        }
    }
    if data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) {
        if let Some(vip) = find_item("вип") {
            let sell_price = (vip.price as f64 * SELL_RATIO) as i64;
            rows.push(vec![InlineKeyboardButton {
                text: format!("Продать: {} — {} сыр.", vip.name, sell_price),
                callback_data: Some(format!("sell_ask_вип{uid_s}")),
                url: None,
                web_app: None,
            }]);
        }
    }
    let has_items = !rows.is_empty();
    rows.push(vec![InlineKeyboardButton {
        text: "⬅️ Назад".to_string(),
        callback_data: Some(format!("shop_main{uid_s}")),
        url: None,
        web_app: None,
    }]);
    let text = if !has_items {
        "🤷‍♂️ У вас нет имущества для продажи.".to_string()
    } else {
        format!(
            "💰 <b>ПРОДАЖА ИМУЩЕСТВА</b>\n\nВыбери предмет, который хочешь продать (ты получишь {}% от стоимости):",
            (SELL_RATIO * 100.0) as i64
        )
    };
    let _ = bot
        .edit_message_text(
            EditMessageTextParams::new(chat_id, message_id, text).markup(Some(
                InlineKeyboardMarkup {
                    inline_keyboard: rows,
                },
            )),
        )
        .await;
}

async fn ask_sell_confirm(
    state: &AppState,
    bot: &BotClient,
    cb: &CallbackQuery,
    item_id: &str,
) {
    let Some(item) = find_item(item_id) else {
        return;
    };
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };

    let (owned_qty, base_sell_price, upgrade_refund) = if item_id == "вип" {
        if !data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("У вас нет VIP-статуса."), true)
                .await;
            return;
        }
        (1, (item.price as f64 * SELL_RATIO) as i64, 0)
    } else {
        let qty = data
            .get("inventory")
            .and_then(|v| v.get(item_id))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if qty <= 0 {
            let _ = bot
                .answer_callback_query(&cb.id, Some("У вас нет этого предмета."), true)
                .await;
            return;
        }
        let base = (item.price as f64 * SELL_RATIO) as i64;
        let mut upg_ref = 0_i64;
        if matches!(item.action, ItemAction::Business) {
            let lvl = data
                .get("biz_levels")
                .and_then(|m| m.get(item_id))
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            let invested: i64 = (1..lvl)
                .map(|l| (item.price as f64 * 0.5 * (l as f64)) as i64)
                .sum();
            upg_ref = (invested as f64 * SELL_RATIO) as i64;
        }
        (qty, base, upg_ref)
    };

    let uid_s = format!("_{user_id}");
    let mut builder = InlineKeyboardBuilder::new();
    if item_id == "вип" || owned_qty <= 1 {
        let total = base_sell_price + upgrade_refund;
        builder = builder.button(
            format!("✅ Да, продать ({total} сыр.)"),
            format!("sell_confirm_{item_id}_1{uid_s}"),
        );
    } else {
        builder = builder.button(
            format!("1 шт. ({base_sell_price} сыр.)"),
            format!("sell_confirm_{item_id}_1{uid_s}"),
        );
        if owned_qty >= 5 {
            let p5 = base_sell_price * 5 + if owned_qty == 5 { upgrade_refund } else { 0 };
            builder = builder.button(
                format!("5 шт. ({p5} сыр.)"),
                format!("sell_confirm_{item_id}_5{uid_s}"),
            );
        }
        let pall = base_sell_price * owned_qty + upgrade_refund;
        builder = builder.button(
            format!("Все ({owned_qty} шт. = {pall} сыр.)"),
            format!("sell_confirm_{item_id}_all{uid_s}"),
        );
    }
    builder = builder.button("❌ Отмена", format!("shop_sell_menu{uid_s}"));
    let markup = if owned_qty <= 1 {
        builder.adjust(1).as_markup()
    } else {
        builder.adjust(2).as_markup()
    };

    let upgrade_note = if upgrade_refund > 0 {
        format!("\n<i>(Включает возврат за улучшения при продаже всех шт.: {upgrade_refund} сыр.)</i>")
    } else {
        String::new()
    };
    let text = if owned_qty <= 1 {
        format!(
            "❓ Вы уверены, что хотите продать <b>{}</b> за <b>{}</b> сыр.?{upgrade_note}",
            item.name,
            base_sell_price + upgrade_refund
        )
    } else {
        format!(
            "💰 <b>Продажа имущества:</b> {}\nУ вас в наличии: <b>{owned_qty} шт.</b>\nБазовая цена продажи: <b>{base_sell_price}</b> сыр./шт.{upgrade_note}\n\nВыберите количество для продажи:",
            item.name
        )
    };
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(markup)))
        .await;
}

async fn process_sell_confirm(
    state: &AppState,
    bot: &BotClient,
    cb: &CallbackQuery,
    raw: &str,
) {
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    let parts: Vec<&str> = raw.split('_').collect();
    let (item_id, req_count_str, owner) = if parts.len() >= 3
        && parts[parts.len() - 1].parse::<i64>().is_ok()
    {
        let oid = parts[parts.len() - 1].parse::<i64>().ok();
        let cnt = parts[parts.len() - 2];
        let end = raw.len() - parts[parts.len() - 1].len() - cnt.len() - 2;
        (&raw[..end], cnt, oid)
    } else if parts.len() >= 2
        && (parts[parts.len() - 1].parse::<i64>().is_ok() || parts[parts.len() - 1] == "all")
    {
        let cnt = parts[parts.len() - 1];
        let end = raw.len() - cnt.len() - 1;
        (&raw[..end], cnt, None)
    } else {
        (raw, "1", None)
    };

    if owner.is_some_and(|oid| oid != user_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню магазина!"), true)
            .await;
        return;
    }

    let Some(item) = find_item(item_id) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Товар не найден."), true)
            .await;
        return;
    };

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
    let _guard = lock.lock().await;

    let Ok(mut data) = state
        .user_mgr
        .get_user_data_locked(eff_cid, user_id, None, None)
        .await
    else {
        return;
    };
    let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);

    let (sold_count, total_payout) = if item_id == "вип" {
        if !data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("У вас больше нет VIP статуса!"), true)
                .await;
            return;
        }
        let price = (item.price as f64 * SELL_RATIO) as i64;
        data["is_vip"] = json!(false);
        data["balance"] = json!(bal + price);
        (1, price)
    } else {
        let mut inv = data
            .get("inventory")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let owned_qty = inv.get(item_id).and_then(|v| v.as_i64()).unwrap_or(0);
        if owned_qty <= 0 {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some("Предмет не найден в вашем инвентаре!"),
                    true,
                )
                .await;
            return;
        }
        let sell_count = if req_count_str == "all" {
            owned_qty
        } else {
            req_count_str.parse::<i64>().unwrap_or(1).min(owned_qty)
        };
        if sell_count <= 0 {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Некорректное количество для продажи."), true)
                .await;
            return;
        }

        let base_unit_price = (item.price as f64 * SELL_RATIO) as i64;
        let mut biz_levels = data
            .get("biz_levels")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let mut upgrade_refund = 0_i64;
        if matches!(item.action, ItemAction::Business) {
            let lvl = biz_levels.get(item_id).and_then(|v| v.as_i64()).unwrap_or(1);
            let invested: i64 = (1..lvl)
                .map(|l| (item.price as f64 * 0.5 * (l as f64)) as i64)
                .sum();
            if sell_count >= owned_qty {
                upgrade_refund = (invested as f64 * SELL_RATIO) as i64;
            }
        }
        let payout = base_unit_price
            .checked_mul(sell_count)
            .and_then(|v| v.checked_add(upgrade_refund))
            .unwrap_or(i64::MAX);

        let new_qty = owned_qty - sell_count;
        if new_qty <= 0 {
            inv.remove(item_id);
            if matches!(item.action, ItemAction::Business) {
                biz_levels.remove(item_id);
            }
        } else {
            inv.insert(item_id.to_string(), json!(new_qty));
        }
        data["inventory"] = Value::Object(inv);
        data["biz_levels"] = Value::Object(biz_levels);
        data["balance"] = json!(bal.saturating_add(payout));
        (sell_count, payout)
    };

    state.user_mgr.set_in_cache(eff_cid, user_id, data.clone()).await;
    state.user_mgr.mark_dirty(eff_cid, user_id);
    drop(_guard);
    let _ = state
        .user_mgr
        .flush_user_cache_immediately(eff_cid, user_id)
        .await;

    let _ = bot
        .answer_callback_query(
            &cb.id,
            Some(&format!("✅ Успешно продано {sold_count} шт. за {total_payout} сыр.!")),
            true,
        )
        .await;
    render_sell_menu(bot, chat_id, msg.message_id, &data, user_id).await;
}
