use std::sync::Arc;

use kazik_db::user_manager::{get_unsettled_transfers_24h, now_secs};
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, Message,
    SendMessageParams,
};
use serde_json::{json, Map, Value};

use crate::escape::escape_html;
use crate::prestige::{
    calculate_user_net_worth, count_user_businesses, get_prestige_perks,
    get_required_business_count, get_tier, get_user_prestige, render_progress_bar, PRESTIGE_TIERS,
};
use crate::shop_catalog::preserve_protected_inventory;
use crate::state::AppState;
use crate::utils::{format_spaces, format_time_left};

const PRESTIGE_COOLDOWN_SECS: f64 = 43_200.0; // 12 часов

pub async fn cmd_prestige(state: &Arc<AppState>, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = user.full_name();

    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), user.username.as_deref())
        .await
    else {
        return;
    };

    let current_level = get_user_prestige(&data);
    let perks = get_prestige_perks(&data);
    let net_worth = calculate_user_net_worth(&data);
    let unsettled_24h = get_unsettled_transfers_24h(&data);
    let eff_net_worth = (net_worth - unsettled_24h).max(0);
    let biz_count = count_user_businesses(&data);
    let last_prestige = data
        .get("last_prestige_time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let now = now_secs();
    let cooldown_left = (PRESTIGE_COOLDOWN_SECS - (now - last_prestige)).max(0.0);

    let safe_name = escape_html(&full_name);
    let mut text = format!(
        "👑 <b>СИСТЕМА ПРЕСТИЖА</b> — {safe_name}\n\n\
         🏅 Текущий ранг: <b>{} {}</b> (Уровень {current_level}/6)\n\
         💼 Капитал: <b>{}</b> сыр.\n",
        perks.badge,
        perks.name,
        format_spaces(net_worth),
    );
    if unsettled_24h > 0 {
        text.push_str(&format!(
            "⏳ В карантине переводов (24ч): <code>-{}</code> сыр. → зачётный капитал: <b>{}</b> сыр.\n",
            format_spaces(unsettled_24h),
            format_spaces(eff_net_worth),
        ));
    }
    text.push_str(&format!("🏭 Бизнесов и авто: <b>{biz_count}</b> шт.\n"));

    if current_level > 0 {
        text.push_str(&format!(
            "\n✨ <b>Активные бонусы:</b>\n\
             • Множитель дохода: <b>x{:.2}</b>\n\
             • Скидка на налоги: <b>-{}%</b>\n\
             • Бонус к удаче в казино: <b>+{}%</b>\n",
            perks.income_multiplier, perks.tax_discount, perks.luck_bonus
        ));
    }

    let Some(next_tier) = get_tier(current_level + 1) else {
        text.push_str(
            "\n👑 <b>Вы достигли вершины! Статус «Абсолют» максимально раскрыт.</b>",
        );
        let markup = InlineKeyboardBuilder::new()
            .button("❌ Закрыть", format!("prestige_close_{user_id}"))
            .adjust(1)
            .as_markup();
        let _ = bot
            .send_message(SendMessageParams::new(chat_id, text).markup(Some(markup)))
            .await;
        return;
    };

    let req_biz = get_required_business_count(next_tier.level);
    let enough_money = eff_net_worth >= next_tier.cost;
    let enough_biz = biz_count >= req_biz;
    let cooldown_ok = cooldown_left <= 0.0;

    let money_bar = render_progress_bar(eff_net_worth, next_tier.cost, 10);
    let biz_bar = render_progress_bar(biz_count, req_biz, 10);

    text.push_str(&format!(
        "\n━━━━━━━━━━━━━━━━━━━━\n\
         🎯 <b>Следующий ранг: {} {} (Престиж {})</b>\n\
         📜 <i>{}</i>\n\n\
         💰 Капитал: {} / <b>{}</b> сыр. {}\n\
         <code>{money_bar}</code>\n\
         🏭 Активы: <b>{biz_count}</b> / <b>{req_biz}</b> шт. {}\n\
         <code>{biz_bar}</code>\n\
         🎁 Стартовый капитал после сброса: <b>{}</b> сыр.\n",
        next_tier.badge,
        next_tier.name,
        next_tier.roman,
        next_tier.desc,
        format_spaces(eff_net_worth),
        format_spaces(next_tier.cost),
        if enough_money { "✅" } else { "❌" },
        if enough_biz { "✅" } else { "❌" },
        format_spaces(next_tier.starting_bonus),
    ));

    if !cooldown_ok {
        text.push_str(&format!(
            "⏱ Кулдаун перерождения: <b>{}</b>\n",
            format_time_left(cooldown_left as i64)
        ));
    }

    let mut kb = InlineKeyboardBuilder::new();
    if enough_money && enough_biz && cooldown_ok {
        kb = kb.button(
            format!("👑 Переродиться в «{}»", next_tier.name),
            format!("prestige_ask_{}_{}", next_tier.level, user_id),
        );
    } else {
        kb = kb.button("🔒 Условия не выполнены", format!("prestige_locked_{user_id}"));
    }
    kb = kb
        .button("❌ Закрыть", format!("prestige_close_{user_id}"))
        .adjust(1);

    let _ = bot
        .send_message(SendMessageParams::new(chat_id, text).markup(Some(kb.as_markup())))
        .await;
}

pub async fn handle_prestige_callback(
    state: &Arc<AppState>,
    bot: &BotClient,
    cb: &CallbackQuery,
) {
    let data = cb.data.as_deref().unwrap_or("");
    if data.starts_with("prestige_locked_") {
        let owner_id = data
            .rsplit('_')
            .next()
            .and_then(|s| s.parse::<i64>().ok());
        if owner_id.is_some_and(|oid| oid != cb.from.id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⛔ Это не ваше меню престижа!"), true)
                .await;
            return;
        }
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("🔒 Накопите нужный капитал, бизнесы/авто и дождитесь конца кулдауна!"),
                true,
            )
            .await;
        return;
    }

    if data.starts_with("prestige_close_") || data.starts_with("prestige_cancel_") {
        let owner_id = data
            .rsplit('_')
            .next()
            .and_then(|s| s.parse::<i64>().ok());
        if owner_id.is_some_and(|oid| oid != cb.from.id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⛔ Это не ваше меню!"), true)
                .await;
            return;
        }
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        if let Some(msg) = &cb.message {
            let _ = bot.delete_message(msg.chat.id, msg.message_id).await;
        }
        return;
    }

    if let Some(rest) = data.strip_prefix("prestige_ask_") {
        ask_prestige_confirm(state, bot, cb, rest).await;
    } else if let Some(rest) = data.strip_prefix("prestige_confirm_") {
        process_prestige_confirm(state, bot, cb, rest).await;
    } else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    }
}

async fn ask_prestige_confirm(
    _state: &Arc<AppState>,
    bot: &BotClient,
    cb: &CallbackQuery,
    rest: &str,
) {
    let parts: Vec<&str> = rest.split('_').collect();
    if parts.len() != 2 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let Ok(target_level) = parts[0].parse::<i64>() else {
        return;
    };
    let Ok(owner_id) = parts[1].parse::<i64>() else {
        return;
    };
    if cb.from.id != owner_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Это не ваше меню престижа!"), true)
            .await;
        return;
    }
    let Some(tier) = get_tier(target_level) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Некорректный уровень престижа."), true)
            .await;
        return;
    };

    let _ = bot.answer_callback_query(&cb.id, None, false).await;
    let Some(msg) = &cb.message else { return };

    let confirm_text = format!(
        "⚠️ <b>ПОДТВЕРЖДЕНИЕ ПЕРЕРОЖДЕНИЯ</b>\n\n\
         Вы собираетесь перейти на ранг <b>{} {} (Престиж {})</b>.\n\n\
         🔥 <b>Что будет сброшено:</b>\n\
         • Баланс → станет <b>{}</b> сыр.\n\
         • Банковский вклад → <b>0</b> сыр.\n\
         • Обычный инвентарь, бизнесы, авто и уровни бизнесов.\n\
         • Навыки (<code>/skills</code>).\n\n\
         🛡 <b>Что сохранится:</b>\n\
         • Ранг Престижа и все его постоянные бонусы.\n\
         • Дикторы, защищённые коллекционные предметы, питомец, VIP-статус.\n\n\
         <i>Вы точно хотите переродиться?</i>",
        tier.badge,
        tier.name,
        tier.roman,
        format_spaces(tier.starting_bonus),
    );

    let markup = InlineKeyboardBuilder::new()
        .button(
            "✅ ДА, ПЕРЕРОДИТЬСЯ!",
            format!("prestige_confirm_{}_{}", target_level, owner_id),
        )
        .button("❌ Отмена", format!("prestige_cancel_{owner_id}"))
        .adjust(1)
        .as_markup();

    let _ = bot
        .edit_message_text(
            EditMessageTextParams::new(msg.chat.id, msg.message_id, confirm_text)
                .markup(Some(markup)),
        )
        .await;
}

async fn process_prestige_confirm(
    state: &Arc<AppState>,
    bot: &BotClient,
    cb: &CallbackQuery,
    rest: &str,
) {
    let parts: Vec<&str> = rest.split('_').collect();
    if parts.len() != 2 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let Ok(target_level) = parts[0].parse::<i64>() else {
        return;
    };
    let Ok(owner_id) = parts[1].parse::<i64>() else {
        return;
    };
    if cb.from.id != owner_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Это не ваше меню престижа!"), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let Some(tier) = get_tier(target_level) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Некорректный уровень престижа."), true)
            .await;
        return;
    };

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, owner_id);
    let lock = state.user_mgr.get_user_lock(eff_cid, owner_id);
    let _guard = lock.lock().await;

    let Ok(mut user_data) = state
        .user_mgr
        .get_user_data_locked(eff_cid, owner_id, None, None)
        .await
    else {
        return;
    };

    if user_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        drop(_guard);
        let _ = bot
            .answer_callback_query(&cb.id, Some("🚫 Вы заблокированы."), true)
            .await;
        return;
    }

    let current_level = get_user_prestige(&user_data);
    if target_level != current_level + 1 || PRESTIGE_TIERS.iter().all(|t| t.level != target_level)
    {
        drop(_guard);
        let _ = bot
            .answer_callback_query(&cb.id, Some("⚠️ Ваш уровень престижа уже изменился!"), true)
            .await;
        return;
    }

    let now = now_secs();
    let last_prestige = user_data
        .get("last_prestige_time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if now - last_prestige < PRESTIGE_COOLDOWN_SECS {
        let left = (PRESTIGE_COOLDOWN_SECS - (now - last_prestige)) as i64;
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some(&format!("⏳ Подождите еще {}", format_time_left(left))),
                true,
            )
            .await;
        return;
    }

    let net_worth = calculate_user_net_worth(&user_data);
    let unsettled_24h = get_unsettled_transfers_24h(&user_data);
    let eff_net_worth = (net_worth - unsettled_24h).max(0);
    let biz_count = count_user_businesses(&user_data);
    let req_biz = get_required_business_count(target_level);

    if eff_net_worth < tier.cost || biz_count < req_biz {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("🔒 Условия перерождения больше не выполняются!"),
                true,
            )
            .await;
        return;
    }

    let old_inv = user_data
        .get("inventory")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_else(Map::new);
    let preserved_inv = preserve_protected_inventory(&old_inv, true);

    user_data["prestige_level"] = json!(target_level);
    user_data["last_prestige_time"] = json!(now);
    user_data["balance"] = json!(tier.starting_bonus);
    user_data["bank_deposit"] = json!(0);
    user_data["inventory"] = Value::Object(preserved_inv);
    user_data["biz_levels"] = json!({});
    user_data["skills"] = json!({});

    state
        .user_mgr
        .set_in_cache(eff_cid, owner_id, user_data)
        .await;
    state.user_mgr.mark_dirty(eff_cid, owner_id);
    drop(_guard);
    let _ = state
        .user_mgr
        .flush_user_cache_immediately(eff_cid, owner_id)
        .await;

    let _ = bot
        .answer_callback_query(&cb.id, Some("👑 Перерождение завершено!"), false)
        .await;

    let safe_name = escape_html(&cb.from.full_name());
    let done_text = format!(
        "🎉 <b>ВЕЛИКОЕ ПЕРЕРОЖДЕНИЕ!</b>\n\n\
         Игрок <b>{safe_name}</b> достиг ранга <b>{} {} (Престиж {})</b>!\n\n\
         💵 Новый стартовый баланс: <b>{}</b> сыр.\n\
         ✨ Бонус дохода: <b>x{:.2}</b> | Налог: <b>-{}%</b> | Удача: <b>+{}%</b>",
        tier.badge,
        tier.name,
        tier.roman,
        format_spaces(tier.starting_bonus),
        tier.income_multiplier,
        tier.tax_discount,
        tier.luck_bonus
    );
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, done_text))
        .await;
}
