use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, InlineKeyboardButton,
    InlineKeyboardMarkup, Message, SendMessageParams,
};
use serde_json::{json, Value};

use crate::shop_catalog::{find_item, ItemAction, MAX_BIZ_LEVEL, SELL_RATIO};
use crate::state::AppState;

const PAGE_SIZE: usize = 15;

fn parse_owner_from_cb(data: &str) -> (&str, Option<i64>) {
    if let Some((left, right)) = data.rsplit_once('_') {
        if let Ok(uid) = right.parse::<i64>() {
            return (left, Some(uid));
        }
    }
    (data, None)
}

fn inventory_main_kb(data: &Value, mut page: usize, user_id: i64) -> InlineKeyboardMarkup {
    let uid_s = format!("_{user_id}");
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    rows.push(vec![InlineKeyboardButton {
        text: "🎁 Бесплатный кейс карт (12ч)".to_string(),
        callback_data: Some(format!("open_free_case_cb{uid_s}")),
        url: None,
        web_app: None,
    }]);

    let meme_cards = data.get("meme_cards").and_then(|v| v.as_object());
    let unique_cards = meme_cards
        .map(|m| m.values().filter(|v| v.as_i64().unwrap_or(0) > 0).count())
        .unwrap_or(0);
    if unique_cards > 0 {
        rows.push(vec![InlineKeyboardButton {
            text: format!("🎴 Моя коллекция карт ({unique_cards}/200)"),
            callback_data: Some(format!("card_page_0{uid_s}")),
            url: None,
            web_app: None,
        }]);
    }

    let inv = data.get("inventory").and_then(|v| v.as_object());
    let biz_levels = data.get("biz_levels").and_then(|v| v.as_object());
    let mut valid_items: Vec<(&str, i64)> = inv
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| {
                    let cnt = v.as_i64().unwrap_or(0);
                    if cnt > 0 && find_item(k).is_some() {
                        Some((k.as_str(), cnt))
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    valid_items.sort_by(|a, b| a.0.cmp(b.0));

    let total_pages = valid_items.len().div_ceil(PAGE_SIZE).max(1);
    if page >= total_pages {
        page = total_pages - 1;
    }
    let start = page * PAGE_SIZE;
    let end = (start + PAGE_SIZE).min(valid_items.len());

    for &(item_id, count) in &valid_items[start..end] {
        let info = find_item(item_id).unwrap();
        let text = if matches!(info.action, ItemAction::Business) {
            let lvl = biz_levels
                .and_then(|m| m.get(item_id))
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            format!("{} (Ур. {lvl}) ({count} шт)", info.name)
        } else {
            format!("{} ({count} шт)", info.name)
        };
        rows.push(vec![InlineKeyboardButton {
            text,
            callback_data: Some(format!("inv_item_{item_id}{uid_s}")),
            url: None,
            web_app: None,
        }]);
    }

    if total_pages > 1 {
        let prev_btn = if page > 0 {
            InlineKeyboardButton {
                text: "⬅️ Назад".to_string(),
                callback_data: Some(format!("inv_page_{}{uid_s}", page - 1)),
                url: None,
                web_app: None,
            }
        } else {
            InlineKeyboardButton {
                text: "⛔️".to_string(),
                callback_data: Some("none".to_string()),
                url: None,
                web_app: None,
            }
        };
        let next_btn = if page + 1 < total_pages {
            InlineKeyboardButton {
                text: "Вперед ➡️".to_string(),
                callback_data: Some(format!("inv_page_{}{uid_s}", page + 1)),
                url: None,
                web_app: None,
            }
        } else {
            InlineKeyboardButton {
                text: "⛔️".to_string(),
                callback_data: Some("none".to_string()),
                url: None,
                web_app: None,
            }
        };
        rows.push(vec![
            prev_btn,
            InlineKeyboardButton {
                text: format!("📄 {}/{}", page + 1, total_pages),
                callback_data: Some("none".to_string()),
                url: None,
                web_app: None,
            },
            next_btn,
        ]);
    }

    rows.push(vec![InlineKeyboardButton {
        text: "❌ Закрыть".to_string(),
        callback_data: Some(format!("inv_close{uid_s}")),
        url: None,
        web_app: None,
    }]);

    InlineKeyboardMarkup {
        inline_keyboard: rows,
    }
}

fn item_detail_kb(item_id: &str, biz_level: i64, user_id: i64) -> InlineKeyboardMarkup {
    let uid_s = format!("_{user_id}");
    let mut builder = InlineKeyboardBuilder::new();
    if let Some(info) = find_item(item_id) {
        if matches!(info.action, ItemAction::Business) {
            if biz_level < MAX_BIZ_LEVEL {
                let cost = (info.price as f64 * 0.5 * (biz_level as f64)) as i64;
                builder = builder.button(
                    format!("⬆️ Улучшить ({cost} сыр.)"),
                    format!("inv_upg_{item_id}{uid_s}"),
                );
            } else {
                builder = builder.button("🌟 Макс. уровень", "none");
            }
        }
    }
    builder = builder
        .button("💰 Продать", format!("inv_sell_{item_id}{uid_s}"))
        .button("⬅️ Назад в инвентарь", format!("inv_main{uid_s}"));
    builder.adjust(1).as_markup()
}

fn inventory_header_text(data: &Value) -> String {
    let meme_cards = data.get("meme_cards").and_then(|v| v.as_object());
    let unique_cards = meme_cards
        .map(|m| m.values().filter(|v| v.as_i64().unwrap_or(0) > 0).count())
        .unwrap_or(0);
    let total_cards: i64 = meme_cards
        .map(|m| m.values().map(|v| v.as_i64().unwrap_or(0).max(0)).sum())
        .unwrap_or(0);

    let mut text = String::from("🎒 <b>ВАШ ИНВЕНТАРЬ И КОЛЛЕКЦИЯ</b>\n\n");
    if unique_cards > 0 {
        text.push_str(&format!(
            "🎴 <b>Коллекция карточек свинок:</b> <code>{unique_cards}/200</code> (всего {total_cards} шт.)\n\n"
        ));
    }
    text.push_str("Нажмите на предмет для управления или откройте карточки:");
    text
}

pub async fn cmd_inventory(state: &AppState, bot: &BotClient, message: &Message) {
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

    let has_items = data
        .get("inventory")
        .and_then(|v| v.as_object())
        .is_some_and(|m| {
            m.iter()
                .any(|(k, v)| v.as_i64().unwrap_or(0) > 0 && find_item(k).is_some())
        });
    let unique_cards = data
        .get("meme_cards")
        .and_then(|v| v.as_object())
        .map(|m| m.values().filter(|v| v.as_i64().unwrap_or(0) > 0).count())
        .unwrap_or(0);

    if !has_items && unique_cards == 0 {
        let _ = bot
            .send_html(
                chat_id,
                "🎒 <b>Ваш инвентарь пуст.</b>\n\nЗагляните в /cases, чтобы получить бесплатный 12-часовой кейс с карточками свинок!",
            )
            .await;
        return;
    }

    let text = inventory_header_text(&data);
    let kb = inventory_main_kb(&data, 0, user.id);
    let _ = bot
        .send_message(SendMessageParams::new(chat_id, text).markup(Some(kb)))
        .await;
}

pub async fn handle_inventory_callback(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let cb_data = cb.data.as_deref().unwrap_or("");
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    if cb_data == "none" {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if cb_data.starts_with("open_free_case_cb") {
        crate::handlers::cards_system::handle_cards_callback(state, bot, cb).await;
        return;
    }

    if cb_data.starts_with("inv_main") {
        let (_, owner) = parse_owner_from_cb(cb_data);
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some("⚠️ Это не ваш инвентарь! Откройте свой через /inv"),
                    true,
                )
                .await;
            return;
        }
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        if let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await {
            let _ = bot
                .edit_message_text(
                    EditMessageTextParams::new(chat_id, msg.message_id, inventory_header_text(&data))
                        .markup(Some(inventory_main_kb(&data, 0, user_id))),
                )
                .await;
        }
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("inv_page_") {
        let (prefix, owner) = parse_owner_from_cb(raw);
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some("⚠️ Это не ваш инвентарь! Откройте свой через /inv"),
                    true,
                )
                .await;
            return;
        }
        let page = prefix.parse::<usize>().unwrap_or(0);
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        if let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await {
            let _ = bot
                .edit_message_text(
                    EditMessageTextParams::new(chat_id, msg.message_id, inventory_header_text(&data))
                        .markup(Some(inventory_main_kb(&data, page, user_id))),
                )
                .await;
        }
        return;
    }

    if cb_data.starts_with("inv_close") {
        let (_, owner) = parse_owner_from_cb(cb_data);
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваш инвентарь!"), true)
                .await;
            return;
        }
        let _ = bot.answer_callback_query(&cb.id, Some("Закрыто."), false).await;
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("inv_item_") {
        let (item_id, owner) = parse_owner_from_cb(raw);
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some("⚠️ Это не ваш инвентарь! Откройте свой через /inv"),
                    true,
                )
                .await;
            return;
        }
        render_item_info(state, bot, cb, item_id).await;
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("inv_upg_") {
        let (item_id, owner) = parse_owner_from_cb(raw);
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваш инвентарь!"), true)
                .await;
            return;
        }
        inv_upgrade(state, bot, cb, item_id).await;
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("inv_sellcf_") {
        confirm_inv_sell(state, bot, cb, raw).await;
        return;
    }

    if let Some(raw) = cb_data.strip_prefix("inv_sell_") {
        let (item_id, owner) = parse_owner_from_cb(raw);
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваш инвентарь!"), true)
                .await;
            return;
        }
        ask_inv_sell(state, bot, cb, item_id).await;
    }
}

async fn render_item_info(
    state: &AppState,
    bot: &BotClient,
    cb: &CallbackQuery,
    item_id: &str,
) {
    let Some(info) = find_item(item_id) else {
        return;
    };
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    let qty = data
        .get("inventory")
        .and_then(|v| v.get(item_id))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if qty <= 0 {
        let _ = bot
            .answer_callback_query(&cb.id, Some("У вас нет этого предмета!"), true)
            .await;
        return;
    }

    let _ = bot.answer_callback_query(&cb.id, None, false).await;
    let biz_level = data
        .get("biz_levels")
        .and_then(|m| m.get(item_id))
        .and_then(|v| v.as_i64())
        .unwrap_or(1);

    let mut text = format!(
        "📦 <b>Предмет:</b> {}\n🎒 <b>Количество:</b> {qty} шт.\n",
        info.name
    );
    if !info.desc.is_empty() {
        text.push_str(&format!("✨ <b>Эффект:</b> {}\n", info.desc));
    }
    if matches!(info.action, ItemAction::Business) {
        let mult = 1.0 + 0.5 * ((biz_level - 1) as f64);
        let income = (info.income as f64 * mult) as i64;
        text.push_str(&format!(
            "📈 <b>Уровень:</b> {biz_level} / {MAX_BIZ_LEVEL}\n\
             💸 <b>Доход в час (за шт):</b> {income} сыр. (Всего: {} сыр./ч)\n",
            income * qty
        ));
        let mut total_invested = info.price;
        for l in 1..biz_level {
            total_invested += (info.price as f64 * 0.5 * (l as f64)) as i64;
        }
        let sell_price = (total_invested as f64 * SELL_RATIO) as i64;
        text.push_str(&format!(
            "💵 <b>Цена продажи:</b> {sell_price} сыр. за шт. (75% от всех вложений)\n\n"
        ));
        if biz_level < MAX_BIZ_LEVEL {
            text.push_str("<i>Улучшение увеличит базовый доход на +50%.</i>");
        }
    } else {
        let sell_price = (info.price as f64 * SELL_RATIO) as i64;
        text.push_str(&format!("💵 <b>Цена продажи:</b> {sell_price} сыр. за шт.\n"));
    }

    let _ = bot
        .edit_message_text(
            EditMessageTextParams::new(chat_id, msg.message_id, text)
                .markup(Some(item_detail_kb(item_id, biz_level, user_id))),
        )
        .await;
}

async fn inv_upgrade(state: &AppState, bot: &BotClient, cb: &CallbackQuery, item_id: &str) {
    let Some(info) = find_item(item_id) else {
        return;
    };
    if !matches!(info.action, ItemAction::Business) {
        return;
    }
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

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

    let qty = data
        .get("inventory")
        .and_then(|v| v.get(item_id))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if qty <= 0 {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ошибка: У вас нет этого бизнеса"), true)
            .await;
        return;
    }

    let mut biz_levels = data
        .get("biz_levels")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let curr_lvl = biz_levels.get(item_id).and_then(|v| v.as_i64()).unwrap_or(1);
    if curr_lvl >= MAX_BIZ_LEVEL {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("Ошибка: Максимальный уровень уже достигнут"),
                true,
            )
            .await;
        return;
    }

    let cost = (info.price as f64 * 0.5 * (curr_lvl as f64)) as i64;
    let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if bal < cost {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ошибка: Недостаточно сыроежек"), true)
            .await;
        return;
    }

    biz_levels.insert(item_id.to_string(), json!(curr_lvl + 1));
    data["balance"] = json!(bal - cost);
    data["biz_levels"] = Value::Object(biz_levels);

    state.user_mgr.set_in_cache(eff_cid, user_id, data).await;
    state.user_mgr.mark_dirty(eff_cid, user_id);
    drop(_guard);
    let _ = state
        .user_mgr
        .flush_user_cache_immediately(eff_cid, user_id)
        .await;

    let _ = bot
        .answer_callback_query(
            &cb.id,
            Some(&format!("🎉 Бизнес {} успешно улучшен!", info.name)),
            true,
        )
        .await;
    render_item_info(state, bot, cb, item_id).await;
}

async fn ask_inv_sell(state: &AppState, bot: &BotClient, cb: &CallbackQuery, item_id: &str) {
    let Some(info) = find_item(item_id) else {
        return;
    };
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    let owned_qty = data
        .get("inventory")
        .and_then(|v| v.get(item_id))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if owned_qty <= 0 {
        let _ = bot
            .answer_callback_query(&cb.id, Some("У вас нет этого предмета!"), true)
            .await;
        return;
    }

    let _ = bot.answer_callback_query(&cb.id, None, false).await;
    let base_unit_price = (info.price as f64 * SELL_RATIO) as i64;
    let mut upgrade_refund = 0_i64;
    if matches!(info.action, ItemAction::Business) {
        let lvl = data
            .get("biz_levels")
            .and_then(|m| m.get(item_id))
            .and_then(|v| v.as_i64())
            .unwrap_or(1);
        let invested: i64 = (1..lvl)
            .map(|l| (info.price as f64 * 0.5 * (l as f64)) as i64)
            .sum();
        upgrade_refund = (invested as f64 * SELL_RATIO) as i64;
    }

    let uid_s = format!("_{user_id}");
    let mut builder = InlineKeyboardBuilder::new();
    if owned_qty == 1 {
        let total_1 = base_unit_price + upgrade_refund;
        builder = builder.button(
            format!("✅ Продать 1 шт. ({total_1} сыр.)"),
            format!("inv_sellcf_{item_id}_1{uid_s}"),
        );
    } else {
        builder = builder.button(
            format!("1 шт. ({base_unit_price} сыр.)"),
            format!("inv_sellcf_{item_id}_1{uid_s}"),
        );
        for n in [5_i64, 10, 50] {
            if owned_qty >= n {
                let p = base_unit_price * n + if owned_qty == n { upgrade_refund } else { 0 };
                builder = builder.button(
                    format!("{n} шт. ({p} сыр.)"),
                    format!("inv_sellcf_{item_id}_{n}{uid_s}"),
                );
            }
        }
        let pall = base_unit_price * owned_qty + upgrade_refund;
        builder = builder.button(
            format!("Все ({owned_qty} шт. = {pall} сыр.)"),
            format!("inv_sellcf_{item_id}_all{uid_s}"),
        );
    }
    builder = builder.button("❌ Отмена", format!("inv_item_{item_id}{uid_s}"));
    let kb = if owned_qty == 1 {
        builder.adjust(1).as_markup()
    } else {
        builder.adjust(2).as_markup()
    };

    let upgrade_note = if upgrade_refund > 0 {
        format!("\n<i>Включает возврат за улучшения при продаже всех шт.: {upgrade_refund} сыр.</i>")
    } else {
        String::new()
    };
    let text = format!(
        "💰 <b>Продажа предмета:</b> <code>{}</code>\n\
         У вас в наличии: <b>{owned_qty} шт.</b>\n\
         Базовая цена продажи: <b>{base_unit_price}</b> сыр./шт.{upgrade_note}\n\n\
         Выберите количество для продажи:",
        info.name
    );
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(kb)))
        .await;
}

async fn confirm_inv_sell(state: &AppState, bot: &BotClient, cb: &CallbackQuery, raw: &str) {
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
    } else if parts.len() >= 2 {
        let cnt = parts[parts.len() - 1];
        let end = raw.len() - cnt.len() - 1;
        (&raw[..end], cnt, None)
    } else {
        (raw, "1", None)
    };

    if owner.is_some_and(|oid| oid != user_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⚠️ Это не ваш инвентарь!"), true)
            .await;
        return;
    }
    let Some(info) = find_item(item_id) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ошибка: Предмет не существует!"), true)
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
    let mut inv = data
        .get("inventory")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let owned_qty = inv.get(item_id).and_then(|v| v.as_i64()).unwrap_or(0);
    if owned_qty <= 0 {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Предмет не найден в инвентаре!"), true)
            .await;
        return;
    }

    let sell_count = if req_count_str == "all" {
        owned_qty
    } else {
        req_count_str.parse::<i64>().unwrap_or(1).min(owned_qty)
    };
    if sell_count <= 0 {
        return;
    }

    let base_unit_price = (info.price as f64 * SELL_RATIO) as i64;
    let mut biz_levels = data
        .get("biz_levels")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let mut upgrade_refund = 0_i64;
    if matches!(info.action, ItemAction::Business) {
        let lvl = biz_levels.get(item_id).and_then(|v| v.as_i64()).unwrap_or(1);
        let invested: i64 = (1..lvl)
            .map(|l| (info.price as f64 * 0.5 * (l as f64)) as i64)
            .sum();
        if sell_count >= owned_qty {
            upgrade_refund = (invested as f64 * SELL_RATIO) as i64;
        }
    }
    let total_payout = base_unit_price
        .checked_mul(sell_count)
        .and_then(|v| v.checked_add(upgrade_refund))
        .unwrap_or(i64::MAX);

    let new_qty = owned_qty - sell_count;
    if new_qty <= 0 {
        inv.remove(item_id);
        if matches!(info.action, ItemAction::Business) {
            biz_levels.remove(item_id);
        }
    } else {
        inv.insert(item_id.to_string(), json!(new_qty));
    }

    let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    data["balance"] = json!(bal.saturating_add(total_payout));
    data["inventory"] = Value::Object(inv);
    data["biz_levels"] = Value::Object(biz_levels);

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
            Some(&format!("✅ Успешно продано {sell_count} шт. за {total_payout} сыр.!")),
            true,
        )
        .await;

    let _ = bot
        .edit_message_text(
            EditMessageTextParams::new(chat_id, msg.message_id, inventory_header_text(&data))
                .markup(Some(inventory_main_kb(&data, 0, user_id))),
        )
        .await;
}
