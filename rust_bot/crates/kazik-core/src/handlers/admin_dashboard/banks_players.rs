use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use kazik_db::user_manager::now_secs;
use kazik_tg::{BotClient, CallbackQuery, ChatPermissions, InlineKeyboardBuilder, Message};
use serde_json::{json, Map, Value};

use crate::diseases::{find_disease, get_active_diseases, infect_full_house, DISEASES};
use crate::escape::escape_html;
use crate::handlers::bank::{
    create_or_update_bank, get_bank_info, invalidate_bank_cache, DEFAULT_DEPOSIT_RATE,
    MAX_DEPOSIT_RATE, MIN_DEPOSIT_RATE,
};
use crate::handlers::cards_system::catalog;
use crate::handlers::pets::PETS_SHOP;
use crate::handlers::skills::SKILLS;
use crate::log_system::log_action;
use crate::prestige::{get_prestige_perks, get_tier, get_user_prestige, PRESTIGE_TIERS};
use crate::shop_catalog::{
    cat_to_index, find_item, get_item_by_ref, index_to_cat, item_index,
    preserve_protected_inventory, resolve_item_id, ItemAction, ITEMS,
};
use crate::state::{AdminFsmState, AppState};

use super::{
    arm_confirmation, cb_i64, clear_fsm, consume_confirmation, edit_or_send_menu,
    execution_asset_path, fmt_money, make_execution_caption, parse_float, parse_int, safe_answer,
    safe_edit, send_or_edit_screen, set_fsm, split_cb,
};

async fn send_banks_list(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    edit_mid: Option<i64>,
) {
    let docs = state
        .db
        .list_collection(&format!("chats/{chat_id}/banks"))
        .await
        .unwrap_or_default();
    let mut text = String::from("🏦 <b>Управление банками чата</b>\n\nСписок зарегистрированных банков:");
    let mut kb = InlineKeyboardBuilder::new();
    if docs.is_empty() {
        text.push_str("\n<i>Банки отсутствуют. Назначьте банкира через кнопку ниже.</i>");
    } else {
        for (doc_id, b_data) in &docs {
            let cap = b_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
            let name = b_data.get("name").and_then(|v| v.as_str()).unwrap_or("Банк");
            kb = kb.button(
                format!("🏛 {} ({} сыр.)", escape_html(name), fmt_money(cap)),
                format!("db_bv_{chat_id}_{doc_id}"),
            );
        }
    }
    let markup = kb
        .button("➕ Создать банк игроку", format!("db_bcr_{chat_id}"))
        .button("⬅️ Назад", format!("db_m_{chat_id}"))
        .adjust(1)
        .as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, text, markup).await;
}

async fn show_bank_detail_screen(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    ui_uid: i64,
    chat_id: i64,
    banker_id: i64,
    edit_mid: Option<i64>,
) {
    let bid_str = banker_id.to_string();
    let Some(bank_data) = get_bank_info(state, chat_id, &bid_str).await else {
        send_banks_list(state, bot, ui_cid, chat_id, edit_mid).await;
        return;
    };
    let u_data = state
        .user_mgr
        .get_user_data(chat_id, banker_id, None, None)
        .await
        .unwrap_or_else(|_| json!({}));
    let banker_status = if u_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        "🔴 ЗАБАНЕН В БОТЕ"
    } else {
        "🟢 Активен"
    };

    let mut total_deposits = 0_i64;
    let mut total_depositors = 0_i64;
    for (_, ud) in state
        .db
        .list_collection(&format!("chats/{chat_id}/users"))
        .await
        .unwrap_or_default()
    {
        let bn = ud
            .get("bank_name")
            .and_then(|v| v.as_i64().map(|n| n.to_string()).or_else(|| v.as_str().map(str::to_string)));
        if bn.as_deref() == Some(bid_str.as_str()) {
            total_deposits += ud.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
            total_depositors += 1;
        }
    }

    let bname = bank_data.get("name").and_then(|v| v.as_str()).unwrap_or("Без названия");
    let owner_name = bank_data.get("banker_name").and_then(|v| v.as_str()).unwrap_or("Игрок");
    let cap = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    let rate = bank_data
        .get("deposit_rate")
        .and_then(|v| v.as_f64())
        .unwrap_or(DEFAULT_DEPOSIT_RATE);

    let text = format!(
        "🏛 <b>Банк: \"{}\"</b>\n\n\
         👤 Владелец: <b>{}</b> (ID: <code>{banker_id}</code>)\n\
         🚨 Статус владельца: <b>{banker_status}</b>\n\n\
         💰 Капитал: <b>{}</b> сыр.\n\
         📈 Процент по вкладам: <b>{rate}%</b> в день\n\
         👥 Вкладчиков: <b>{total_depositors}</b> (Всего вкладов: <b>{}</b> сыр.)\n\n\
         ⚙️ Уровни улучшений:\n\
         🛡 Броневики: {}/5\n\
         💼 Вместимость: {}/5\n\
         👔 Доля банкира: {}/5\n\
         📈 Маркетинг: {}/5\n\
         🔐 Охрана: {}/5",
        escape_html(bname),
        escape_html(owner_name),
        fmt_money(cap),
        fmt_money(total_deposits),
        bank_data.get("upgrade_armor").and_then(|v| v.as_i64()).unwrap_or(0),
        bank_data.get("upgrade_earnings").and_then(|v| v.as_i64()).unwrap_or(0),
        bank_data.get("upgrade_banker").and_then(|v| v.as_i64()).unwrap_or(0),
        bank_data.get("upgrade_marketing").and_then(|v| v.as_i64()).unwrap_or(0),
        bank_data.get("upgrade_security").and_then(|v| v.as_i64()).unwrap_or(0),
    );
    let markup = InlineKeyboardBuilder::new()
        .button("👤 Сменить владельца", format!("db_bo_{chat_id}_{banker_id}"))
        .button("💰 Капитал", format!("db_bc_{chat_id}_{banker_id}"))
        .button("📈 Ставка %", format!("db_br_{chat_id}_{banker_id}"))
        .button("🗑 Удалить банк", format!("db_bd_{chat_id}_{banker_id}"))
        .button("⬅️ К списку банков", format!("db_b_{chat_id}"))
        .adjust_rows(&[2, 2, 1])
        .as_markup();
    edit_or_send_menu(state, bot, ui_cid, ui_uid, edit_mid, text, markup).await;
}

pub async fn show_player_details_screen(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    ui_uid: i64,
    chat_id: i64,
    target_id: i64,
    edit_mid: Option<i64>,
) {
    let data = state
        .user_mgr
        .get_user_data(chat_id, target_id, None, None)
        .await
        .unwrap_or_else(|_| json!({}));

    let vip = if data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) { "👑 Да" } else { "❌ Нет" };
    let banker = if data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) { "💼 Да" } else { "❌ Нет" };
    let ban = if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) { "🚫 Забанен" } else { "🟢 Активен" };
    let hidden = if data.get("hide_in_top").and_then(|v| v.as_bool()).unwrap_or(false) { "👁 Скрыт" } else { "🟢 Виден" };
    let warns_cnt = data.get("warns").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let full_name = escape_html(data.get("full_name").and_then(|v| v.as_str()).unwrap_or("Игрок"));
    let username = data.get("username").and_then(|v| v.as_str()).unwrap_or("нет");
    let reputation = data.get("reputation").and_then(|v| v.as_i64()).unwrap_or(0);
    let escort = data.get("escort_count").and_then(|v| v.as_i64()).unwrap_or(0);
    let role = data.get("custom_role").and_then(|v| v.as_str()).unwrap_or("Нет");

    let pet_text = if let Some(p_obj) = data.get("pet").and_then(|v| v.as_object()) {
        if let Some(pid) = p_obj.get("id").and_then(|v| v.as_str()) {
            let p_name = PETS_SHOP.iter().find(|p| p.id == pid).map(|p| p.name).unwrap_or(pid);
            let hrs = (now_secs() - p_obj.get("last_fed").and_then(|v| v.as_f64()).unwrap_or(0.0)) / 3600.0;
            if hrs > 48.0 {
                format!("{p_name} (Сбежал/Голодает)")
            } else {
                format!("{p_name} (Сыт, кормили {}ч назад)", hrs as i64)
            }
        } else {
            "Нет".to_string()
        }
    } else {
        "Нет".to_string()
    };

    let sk_map = data.get("skills").and_then(|v| v.as_object());
    let sk_text = SKILLS
        .iter()
        .map(|s| {
            let lvl = sk_map.and_then(|m| m.get(s.id)).and_then(|v| v.as_i64()).unwrap_or(0);
            format!("{}: {lvl}/5", s.name)
        })
        .collect::<Vec<_>>()
        .join(" | ");

    let total_debt: i64 = data
        .get("debts")
        .and_then(|v| v.as_object())
        .map(|m| m.values().filter_map(|x| x.as_i64()).sum())
        .unwrap_or(0);
    let debt_text = if total_debt > 0 {
        format!("<b>{}</b> сыр.", fmt_money(total_debt))
    } else {
        "Нет".to_string()
    };

    let active_dis = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, target_id, Some(&data)).await;
    let dis_names: Vec<&str> = active_dis
        .iter()
        .filter_map(|id| find_disease(id).map(|d| d.name))
        .collect();
    let dis_text = if dis_names.is_empty() {
        "Здоров(а)".to_string()
    } else {
        dis_names.join(", ")
    };

    let inv_text = data
        .get("inventory")
        .and_then(|v| v.as_object())
        .map(|m| {
            m.iter()
                .map(|(k, v)| format!("{} (x{})", find_item(k).map(|i| i.name).unwrap_or(k), v.as_i64().unwrap_or(0)))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Пусто".to_string());

    let p_lvl = get_user_prestige(&data);
    let p_info = get_prestige_perks(&data);
    let quarantine = kazik_db::user_manager::get_unsettled_transfers_24h(&data);

    let text = format!(
        "👤 <b>Управление игроком: {full_name}</b>\n\
         📱 ID: <code>{target_id}</code> | 🏷 @{username}\n\n\
         💰 Баланс: <b>{}</b> сыр.\n\
         🎖 Престиж: <b>[{p_lvl}/6] {} {}</b>\n\
         🛡 Карантин (Anti-Boost): <b>{}</b> сыр.\n\
         📈 Репутация: <b>{reputation}</b>\n\
         🎭 Роль: <b>{}</b>\n\
         🔞 Выебан(а): <b>{escort}</b> раз\n\
         💸 Долги: {debt_text}\n\
         👑 VIP: <b>{vip}</b>\n\
         💼 Банкир: <b>{banker}</b>\n\
         🚫 Статус: <b>{ban}</b>\n\
         👁 В топе: <b>{hidden}</b>\n\
         ⚠️ Варны: <b>{warns_cnt}/3</b>\n\
         🩺 Болезни: <i>{dis_text}</i>\n\
         🐾 Питомец: <i>{pet_text}</i>\n\
         🎯 Навыки: <i>{sk_text}</i>\n\
         📦 Инвентарь: <i>{inv_text}</i>",
        fmt_money(balance),
        p_info.badge,
        p_info.name,
        fmt_money(quarantine),
        escape_html(role),
    );

    let markup = InlineKeyboardBuilder::new()
        .button("💵 Выдать сыр", format!("db_pma_{chat_id}_{target_id}"))
        .button("💰 Уст. баланс", format!("db_pms_{chat_id}_{target_id}"))
        .button("🎖 Престиж", format!("db_pprestige_menu_{chat_id}_{target_id}"))
        .button("🃏 Карточки", format!("db_pcards_menu_{chat_id}_{target_id}"))
        .button("🛡 Карантин", format!("db_pquarantine_menu_{chat_id}_{target_id}"))
        .button("🎒 Вещи", format!("db_pim_{chat_id}_{target_id}"))
        .button("👑 VIP +/-", format!("db_ptv_{chat_id}_{target_id}"))
        .button("💼 Банкир +/-", format!("db_ptb_{chat_id}_{target_id}"))
        .button("🚫 Бан +/-", format!("db_ptban_{chat_id}_{target_id}"))
        .button("👁 Топ +/-", format!("db_pth_{chat_id}_{target_id}"))
        .button("⚠️ Варн +", format!("db_pwa_{chat_id}_{target_id}"))
        .button("🧼 Варн -", format!("db_pwr_{chat_id}_{target_id}"))
        .button("🩺 ЗППП", format!("db_pdiseases_menu_{chat_id}_{target_id}"))
        .button("🔇 Мут", format!("db_pmute_menu_{chat_id}_{target_id}"))
        .button("🐾 Питомцы", format!("db_ppet_menu_{chat_id}_{target_id}"))
        .button("🎯 Навыки", format!("db_pskills_menu_{chat_id}_{target_id}"))
        .button("💸 Долги", format!("db_pdebts_menu_{chat_id}_{target_id}"))
        .button("📈 Репутация", format!("db_prep_prompt_{chat_id}_{target_id}"))
        .button("🔞 Выебан(а)", format!("db_pesc_prompt_{chat_id}_{target_id}"))
        .button("🎭 Роль", format!("db_prole_prompt_{chat_id}_{target_id}"))
        .button("🔄 Сбросить FSM", format!("db_pfsm_reset_{chat_id}_{target_id}"))
        .button("⚡️ Казнить!", format!("db_pexecute_ask_{chat_id}_{target_id}"))
        .button("🧹 Полный сброс", format!("db_pwi_{chat_id}_{target_id}"))
        .button("⬅️ Назад", format!("db_m_{chat_id}"))
        .adjust_rows(&[2, 3, 3, 2, 2, 2, 3, 3, 2, 2])
        .as_markup();

    edit_or_send_menu(state, bot, ui_cid, ui_uid, edit_mid, text, markup).await;
}

async fn send_pinv_menu(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    target_id: i64,
    edit_mid: Option<i64>,
) {
    let data = state
        .user_mgr
        .get_user_data(chat_id, target_id, None, None)
        .await
        .unwrap_or_else(|_| json!({}));
    let inv_lines = data
        .get("inventory")
        .and_then(|v| v.as_object())
        .map(|m| {
            m.iter()
                .map(|(k, v)| format!("• {}: <b>{} шт.</b>", find_item(k).map(|i| i.name).unwrap_or(k), v.as_i64().unwrap_or(0)))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "<i>Инвентарь пуст.</i>".to_string());

    let text = format!(
        "🎒 <b>Управление инвентарём</b>\n\n👤 Игрок ID: <code>{target_id}</code>\n\n<b>Текущие вещи:</b>\n{inv_lines}\n\nВыберите действие или категорию:"
    );
    let markup = InlineKeyboardBuilder::new()
        .button("🏢 Бизнесы", format!("db_pic_{chat_id}:{target_id}:0:0"))
        .button("🚗 Машины", format!("db_pic_{chat_id}:{target_id}:0:1"))
        .button("🌟 Престиж", format!("db_pic_{chat_id}:{target_id}:0:2"))
        .button("🎒 Прочее", format!("db_pic_{chat_id}:{target_id}:0:3"))
        .button("🐰 Дикторы", format!("db_pic_{chat_id}:{target_id}:0:4"))
        .button("🔍 Выдать по названию / ID", format!("db_pisr_{chat_id}_{target_id}"))
        .button("🧹 Очистить инвентарь", format!("db_pia_{chat_id}_{target_id}_clear"))
        .button("⬅️ Назад к профилю", format!("db_pv_{chat_id}_{target_id}"))
        .adjust_rows(&[2, 2, 1, 1, 1, 1])
        .as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, text, markup).await;
}

async fn send_pinv_cat(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    target_id: i64,
    page: usize,
    cat_code: usize,
    edit_mid: Option<i64>,
) {
    let cat = index_to_cat(cat_code);
    let items_list: Vec<_> = ITEMS.iter().filter(|i| i.cat == cat).collect();
    let page_size = 6;
    let total_pages = (items_list.len().max(1) + page_size - 1) / page_size;
    let page = page.min(total_pages.saturating_sub(1));
    let start = page * page_size;
    let end = (start + page_size).min(items_list.len());

    let data = state
        .user_mgr
        .get_user_data(chat_id, target_id, None, None)
        .await
        .unwrap_or_else(|_| json!({}));
    let inv = data.get("inventory").and_then(|v| v.as_object());

    let cat_title = crate::shop_catalog::category_name(cat);
    let text = format!(
        "🎒 <b>Категория: {cat_title}</b>\n\
         👤 Игрок ID: <code>{target_id}</code> | Страница: <b>{}/{total_pages}</b>\n\n\
         Нажимайте ➖ или ➕ для изменения количества:",
        page + 1
    );
    let mut kb = InlineKeyboardBuilder::new();
    let mut layout = Vec::new();
    for item in &items_list[start..end] {
        let qty = inv.and_then(|m| m.get(item.id)).and_then(|v| v.as_i64()).unwrap_or(0);
        let idx = item_index(item.id).unwrap_or(0);
        kb = kb
            .button("➖", format!("db_pich_{chat_id}:{target_id}:m:{page}:{idx}"))
            .button(format!("{} ({qty})", item.name), format!("db_piq_{chat_id}:{target_id}:{idx}"))
            .button("➕", format!("db_pich_{chat_id}:{target_id}:p:{page}:{idx}"));
        layout.push(3);
    }
    if total_pages > 1 {
        let prev = page.saturating_sub(1);
        let next = (page + 1).min(total_pages - 1);
        kb = kb
            .button("◀️ Назад", format!("db_pic_{chat_id}:{target_id}:{prev}:{cat_code}"))
            .button(format!("Стр. {}/{total_pages}", page + 1), "db_noop")
            .button("Вперед ▶️", format!("db_pic_{chat_id}:{target_id}:{next}:{cat_code}"));
        layout.push(3);
    }
    if cat == "tayniy_baniy" {
        kb = kb
            .button("🎁 Выдать ВСЕ 70 дикторов (x1)", format!("db_pial_{chat_id}_{target_id}_4"))
            .button("🌌 ТОП-5 (#66-70)", format!("db_pidtop5_{chat_id}_{target_id}"))
            .button("👑 #70 Антигравити", format!("db_pidtop1_{chat_id}_{target_id}"));
        layout.extend([1, 2]);
    } else {
        kb = kb.button("🎁 Выдать всё в категории (x1)", format!("db_pial_{chat_id}_{target_id}_{cat_code}"));
        layout.push(1);
    }
    kb = kb
        .button("🧹 Очистить эту категорию", format!("db_picl_{chat_id}_{target_id}_{cat_code}"))
        .button("⬅️ Назад к категориям", format!("db_pim_{chat_id}_{target_id}"));
    layout.extend([1, 1]);
    send_or_edit_screen(bot, ui_cid, edit_mid, text, kb.adjust_rows(&layout).as_markup()).await;
}

async fn send_cards_menu(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    target_id: i64,
    page: usize,
    edit_mid: Option<i64>,
) {
    let data = state
        .user_mgr
        .get_user_data(chat_id, target_id, None, None)
        .await
        .unwrap_or_else(|_| json!({}));
    let cards_map = data.get("meme_cards").and_then(|v| v.as_object());
    let total_cards: i64 = cards_map.map(|m| m.values().filter_map(|v| v.as_i64()).sum()).unwrap_or(0);
    let cat = catalog();
    let page_size = 8;
    let total_pages = (cat.sorted_keys.len().max(1) + page_size - 1) / page_size;
    let page = page.min(total_pages.saturating_sub(1));
    let start = page * page_size;
    let end = (start + page_size).min(cat.sorted_keys.len());

    let text = format!(
        "🃏 <b>Коллекция карточек свинок</b>\n\
         👤 Игрок ID: <code>{target_id}</code> | Страница: <b>{}/{total_pages}</b>\n\n\
         Всего карточек в коллекции: <b>{total_cards} шт.</b>",
        page + 1
    );
    let mut kb = InlineKeyboardBuilder::new();
    let mut layout = Vec::new();
    for cid in &cat.sorted_keys[start..end] {
        let qty = cards_map.and_then(|m| m.get(cid)).and_then(|v| v.as_i64()).unwrap_or(0);
        let cname = &cat.by_id[cid].name;
        kb = kb
            .button("➖", format!("db_pcard_ch_{chat_id}:{target_id}:m:{page}:{cid}"))
            .button(format!("{cname} ({qty})"), "db_noop")
            .button("➕", format!("db_pcard_ch_{chat_id}:{target_id}:p:{page}:{cid}"));
        layout.push(3);
    }
    if total_pages > 1 {
        let prev = page.saturating_sub(1);
        let next = (page + 1).min(total_pages - 1);
        kb = kb
            .button("◀️ Назад", format!("db_pcards_menu_{chat_id}:{target_id}:{prev}"))
            .button(format!("Стр. {}/{total_pages}", page + 1), "db_noop")
            .button("Вперед ▶️", format!("db_pcards_menu_{chat_id}:{target_id}:{next}"));
        layout.push(3);
    }
    kb = kb
        .button("🎁 Выдать все карты x1", format!("db_pcard_all_{chat_id}_{target_id}"))
        .button("⬅️ Назад к профилю", format!("db_pv_{chat_id}_{target_id}"));
    layout.extend([1, 1]);
    send_or_edit_screen(bot, ui_cid, edit_mid, text, kb.adjust_rows(&layout).as_markup()).await;
}

async fn send_debts_menu(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    ui_uid: i64,
    chat_id: i64,
    target_id: i64,
    edit_mid: Option<i64>,
) {
    let data = state
        .user_mgr
        .get_user_data(chat_id, target_id, None, None)
        .await
        .unwrap_or_else(|_| json!({}));
    let debts = data.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let mut text = format!("💸 <b>Управление долгами</b>\n\n👤 Игрок ID: <code>{target_id}</code>\n\n");
    let mut kb = InlineKeyboardBuilder::new();
    let mut debt_keys = Vec::new();
    if debts.is_empty() {
        text.push_str("<i>У игрока нет активных долгов.</i>");
    } else {
        for (idx, (k, v)) in debts.iter().enumerate() {
            debt_keys.push(k.clone());
            let amt = v.as_i64().unwrap_or(0);
            let line = if let Some(rest) = k.strip_prefix("bank_") {
                let bid = rest.split('_').next().unwrap_or("0");
                let bname = get_bank_info(state, chat_id, bid)
                    .await
                    .and_then(|b| b.get("name").and_then(|n| n.as_str()).map(str::to_string))
                    .unwrap_or_else(|| format!("Банк {bid}"));
                format!("🏦 {}: <b>{}</b> сыр.", escape_html(&bname), fmt_money(amt))
            } else {
                let cname = if let Ok(cuid) = k.parse::<i64>() {
                    state
                        .user_mgr
                        .get_user_data(chat_id, cuid, None, None)
                        .await
                        .ok()
                        .and_then(|d| d.get("full_name").and_then(|n| n.as_str()).map(str::to_string))
                        .unwrap_or_else(|| format!("Игрок {k}"))
                } else {
                    format!("Игрок {k}")
                };
                format!("👤 {}: <b>{}</b> сыр.", escape_html(&cname), fmt_money(amt))
            };
            text.push_str(&format!("{}. {line}\n", idx + 1));
            kb = kb.button(
                format!("🗑 Списать долг {}", idx + 1),
                format!("db_pdebts_del_{chat_id}_{target_id}_{idx}"),
            );
        }
    }
    set_fsm(
        state,
        ui_cid,
        ui_uid,
        AdminFsmState {
            debt_keys,
            chat_id,
            target_user_id: Some(target_id),
            ..Default::default()
        },
    );
    let markup = kb
        .button("➕ Выдать долг", format!("db_pdebts_add_{chat_id}_{target_id}"))
        .button("🧹 Простить ВСЕ долги", format!("db_pdebts_clear_{chat_id}_{target_id}"))
        .button("⬅️ Назад к профилю", format!("db_pv_{chat_id}_{target_id}"))
        .adjust(1)
        .as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, text, markup).await;
}

pub async fn try_handle_callback(
    state: &Arc<AppState>,
    bot: &BotClient,
    cb: &CallbackQuery,
    msg: &Message,
    data: &str,
) -> bool {
    let parts = split_cb(data);
    let ui_cid = msg.chat.id;
    let mid = msg.message_id;
    let uid = cb.from.id;

    // ─── BANKS ───
    if data.starts_with("db_b_") {
        let Some(cid) = cb_i64(&parts, 2) else { return true };
        send_banks_list(state, bot, ui_cid, cid, Some(mid)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_bv_") {
        if let (Some(cid), Some(bid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            show_bank_detail_screen(state, bot, ui_cid, uid, cid, bid, Some(mid)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_bc_") {
        if let (Some(cid), Some(bid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_bank_capital".into(), chat_id: cid, banker_id: Some(bid),
                menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_bv_{cid}_{bid}")).as_markup();
            safe_edit(bot, ui_cid, mid, "💰 <b>Изменение капитала банка</b>\n\nВведите новую сумму ликвидности:".into(), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_br_") {
        if let (Some(cid), Some(bid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_bank_rate".into(), chat_id: cid, banker_id: Some(bid),
                menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_bv_{cid}_{bid}")).as_markup();
            safe_edit(bot, ui_cid, mid, format!("📈 <b>Изменение процентной ставки</b>\n\nВведите процент ({MIN_DEPOSIT_RATE}..{MAX_DEPOSIT_RATE}):"), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_bo_") {
        if let (Some(cid), Some(bid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_bank_new_owner".into(), chat_id: cid, banker_id: Some(bid),
                menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_bv_{cid}_{bid}")).as_markup();
            safe_edit(bot, ui_cid, mid, "👤 <b>Смена владельца банка</b>\n\nОтправьте @username или Telegram ID нового владельца:".into(), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_bd_") {
        if let (Some(cid), Some(bid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            let b_name = get_bank_info(state, cid, &bid.to_string()).await
                .and_then(|b| b.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .unwrap_or_else(|| "Банк".into());
            let kb = InlineKeyboardBuilder::new()
                .button("🗑 Удалить и вернуть средства", format!("db_bdc_{cid}_{bid}_refund"))
                .button("🔥 Списать без возврата (Вайп)", format!("db_bdc_{cid}_{bid}_norefund"))
                .button("❌ Отмена", format!("db_bv_{cid}_{bid}"))
                .adjust(1).as_markup();
            arm_confirmation(state, ui_cid, uid, &kb);
            safe_edit(bot, ui_cid, mid, format!(
                "⚠️ <b>Удаление банка \"{}\"</b>\n\n1. <b>С возвратом средств</b> — вклады вернутся игрокам.\n2. <b>Без возврата</b> — вклады сгорают.",
                escape_html(&b_name)
            ), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_bdc_") {
        if !consume_confirmation(state, ui_cid, uid, data) {
            safe_answer(bot, cb, Some("Подтверждение устарело. Откройте действие заново."), true).await;
            return true;
        }
        if let (Some(cid), Some(bid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            let mode = parts.get(4).copied().unwrap_or("norefund");
            let bid_s = bid.to_string();
            let bname = get_bank_info(state, cid, &bid_s).await.and_then(|b| b.get("name").and_then(|v| v.as_str()).map(str::to_string));
            state.user_mgr.clear_user_cache_safely().await;
            let mut depositors = 0_i64;
            let mut refunded = 0_i64;
            for (duid_s, ud) in state.db.list_collection(&format!("chats/{cid}/users")).await.unwrap_or_default() {
                let bn = ud.get("bank_name").and_then(|v| v.as_i64().map(|n| n.to_string()).or_else(|| v.as_str().map(str::to_string)));
                if bn.as_deref() == Some(bid_s.as_str()) {
                    if let Ok(duid) = duid_s.parse::<i64>() {
                        let dep = ud.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
                        let bal = ud.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
                        let credit = if mode == "refund" { dep } else { 0 };
                        let _ = state.db.set_doc(&format!("chats/{cid}/users/{duid}"), json!({
                            "balance": bal + credit, "bank_deposit": 0, "bank_name": Value::Null, "deposit_start_time": 0
                        }), true).await;
                        state.user_mgr.invalidate_user_cache(cid, duid).await;
                        depositors += 1;
                        refunded += credit;
                    }
                }
            }
            let _ = state.user_mgr.update_user_field(cid, bid, "is_banker", json!(false)).await;
            let _ = state.db.delete_doc(&format!("chats/{cid}/banks/{bid}")).await;
            invalidate_bank_cache(state, cid, Some(bid), bname.as_deref());
            let txt = if mode == "refund" {
                format!("✅ Банк удалён. Возвращены вклады: {depositors} игрокам на {} сыр.", fmt_money(refunded))
            } else {
                format!("🔥 Банк стёрт из базы. Аннулированы вклады: {depositors} игроков.")
            };
            safe_edit(bot, ui_cid, mid, txt, None).await;
            safe_answer(bot, cb, Some("Банк успешно удалён!"), true).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            send_banks_list(state, bot, ui_cid, cid, Some(mid)).await;
        }
        return true;
    }
    if data.starts_with("db_bcr_") {
        if let Some(cid) = cb_i64(&parts, 2) {
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_bank_create_user".into(), chat_id: cid, menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_b_{cid}")).as_markup();
            safe_edit(bot, ui_cid, mid, "➕ <b>Назначение банкира и создание банка</b>\n\nШаг 1: Введите @username или Telegram ID:".into(), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }

    // ─── PLAYERS ───
    if data.starts_with("db_p_") {
        if let Some(cid) = cb_i64(&parts, 2) {
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_player_search".into(), chat_id: cid, menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_m_{cid}")).as_markup();
            safe_edit(bot, ui_cid, mid, "🔍 <b>Управление игроками</b>\n\nОтправьте @username или числовой Telegram ID игрока:".into(), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pv_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            clear_fsm(state, ui_cid, uid);
            show_player_details_screen(state, bot, ui_cid, uid, cid, tid, Some(mid)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if let Some((prefix, field, label)) = [
        ("db_ptv_", "is_vip", "VIP-статус"),
        ("db_ptb_", "is_banker", "Статус банкира"),
        ("db_ptban_", "is_banned", "Бан-статус"),
        ("db_pth_", "hide_in_top", "Скрытность в топе"),
    ]
    .iter()
    .find(|(p, _, _)| data.starts_with(*p))
    .copied()
    {
        let _ = prefix;
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                let next = !d.get(field).and_then(|v| v.as_bool()).unwrap_or(false);
                let _ = state.user_mgr.update_user_field(cid, tid, field, json!(next)).await;
                let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
                safe_answer(bot, cb, Some(&format!("{label}: {next}")), false).await;
                show_player_details_screen(state, bot, ui_cid, uid, cid, tid, Some(mid)).await;
            }
        }
        return true;
    }
    if data.starts_with("db_pwa_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                let mut warns = d.get("warns").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                warns.push(json!({"reason": "Выдано через Единую Панель Создателя", "time": now_secs() as i64, "by": uid}));
                let cnt = warns.len();
                let _ = state.user_mgr.update_user_field(cid, tid, "warns", Value::Array(warns)).await;
                if cnt >= 3 {
                    let _ = state.user_mgr.update_user_field(cid, tid, "is_banned", json!(true)).await;
                    let _ = bot.ban_chat_member(cid, tid, None).await;
                    safe_answer(bot, cb, Some("Варн выдан! Бан за 3/3 варнов."), true).await;
                } else {
                    safe_answer(bot, cb, Some(&format!("Предупреждение выдано. Всего: {cnt}/3")), false).await;
                }
                let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
                show_player_details_screen(state, bot, ui_cid, uid, cid, tid, Some(mid)).await;
            }
        }
        return true;
    }
    if data.starts_with("db_pwr_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                let mut warns = d.get("warns").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                if warns.pop().is_some() {
                    let left = warns.len();
                    let _ = state.user_mgr.update_user_field(cid, tid, "warns", Value::Array(warns)).await;
                    let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
                    safe_answer(bot, cb, Some(&format!("Варн снят. Осталось: {left}/3")), false).await;
                } else {
                    safe_answer(bot, cb, Some("У этого игрока нет предупреждений."), true).await;
                }
                show_player_details_screen(state, bot, ui_cid, uid, cid, tid, Some(mid)).await;
            }
        }
        return true;
    }
    if data.starts_with("db_pwi_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            let kb = InlineKeyboardBuilder::new()
                .button("🧹 Подтвердить полный сброс", format!("db_pwic_{cid}_{tid}"))
                .button("❌ Отмена", format!("db_pv_{cid}_{tid}"))
                .adjust(1).as_markup();
            arm_confirmation(state, ui_cid, uid, &kb);
            safe_edit(bot, ui_cid, mid, format!("⚠️ <b>ВНИМАНИЕ: Вайп игрока</b>\n\nПолностью обнулить профиль ID <code>{tid}</code>? Необратимо!"), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pwic_") {
        if !consume_confirmation(state, ui_cid, uid, data) {
            safe_answer(bot, cb, Some("Подтверждение устарело."), true).await;
            return true;
        }
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            let _ = state.user_mgr.wipe_user_data(cid, tid, None).await;
            safe_answer(bot, cb, Some("Данные игрока полностью обнулены!"), true).await;
            show_player_details_screen(state, bot, ui_cid, uid, cid, tid, Some(mid)).await;
        }
        return true;
    }
    if data.starts_with("db_pma_") || data.starts_with("db_pms_") {
        let is_add = data.starts_with("db_pma_");
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: if is_add { "waiting_for_player_money_add" } else { "waiting_for_player_money_set" }.into(),
                chat_id: cid, target_user_id: Some(tid), menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_pv_{cid}_{tid}")).as_markup();
            let prompt = if is_add {
                "💵 <b>Выдача сыроежек игроку</b>\n\nВведите сумму (можно со знаком минус):"
            } else {
                "💰 <b>Установка точного баланса</b>\n\nВведите новую сумму наличного баланса:"
            };
            safe_edit(bot, ui_cid, mid, prompt.into(), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pdiseases_menu_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let active = get_active_diseases(&state.db, &state.cache, &state.user_mgr, cid, tid, None).await;
            let status_txt = active.iter().filter_map(|id| find_disease(id).map(|d| d.name)).collect::<Vec<_>>().join(", ");
            let mut kb = InlineKeyboardBuilder::new()
                .button("🧼 Вылечить всё", format!("db_pdis_cure_{cid}_{tid}"))
                .button("🤮 Полный букет ЗППП", format!("db_pdis_inf_{cid}_{tid}_fullhouse"));
            for d in DISEASES {
                let pfx = if active.iter().any(|x| x == d.id) { "🟢" } else { "🦠" };
                kb = kb.button(format!("{pfx} {}", d.name), format!("db_pdis_inf_{cid}_{tid}_{}", d.id));
            }
            kb = kb.button("⬅️ Назад к профилю", format!("db_pv_{cid}_{tid}"));
            let mut pat = vec![2];
            pat.extend(vec![2; (DISEASES.len() + 1) / 2]);
            pat.push(1);
            safe_edit(bot, ui_cid, mid, format!(
                "🩺 <b>Управление заболеваниями (ЗППП)</b>\n\n👤 Игрок ID: <code>{tid}</code>\n🦠 Активные болезни: <b>{}</b>",
                if status_txt.is_empty() { "Здоров(а)" } else { &status_txt }
            ), Some(kb.adjust_rows(&pat).as_markup())).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pdis_cure_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let _ = state.user_mgr.update_user_field(cid, tid, "diseases", json!({})).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            safe_answer(bot, cb, Some("✅ Все болезни вылечены!"), true).await;
            let _ = Box::pin(try_handle_callback(state, bot, &CallbackQuery { data: Some(format!("db_pdiseases_menu_{cid}_{tid}")), ..cb.clone() }, msg, &format!("db_pdiseases_menu_{cid}_{tid}"))).await;
        }
        return true;
    }
    if data.starts_with("db_pdis_inf_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let dis_id = parts[5..].join("_");
            if dis_id == "fullhouse" {
                let _ = infect_full_house(&state.config, &state.user_mgr, cid, tid).await;
                safe_answer(bot, cb, Some("✅ Игрок заражён всеми болезнями!"), true).await;
            } else if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                let mut cur = d.get("diseases").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                let dname = find_disease(&dis_id).map(|x| x.name).unwrap_or(&dis_id);
                if cur.get(&dis_id).and_then(|v| v.as_f64()).is_some_and(|exp| exp > now_secs()) {
                    cur.remove(&dis_id);
                    safe_answer(bot, cb, Some(&format!("🧼 Вылечено: {dname}!")), true).await;
                } else {
                    cur.insert(dis_id.clone(), json!(now_secs() + 3600.0));
                    safe_answer(bot, cb, Some(&format!("🦠 Заражён: {dname}!")), true).await;
                }
                let _ = state.user_mgr.update_user_field(cid, tid, "diseases", Value::Object(cur)).await;
                let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            }
            let next_cb = format!("db_pdiseases_menu_{cid}_{tid}");
            let _ = Box::pin(try_handle_callback(state, bot, cb, msg, &next_cb)).await;
        }
        return true;
    }

    // ─── INVENTORY ───
    if data.starts_with("db_pim_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            send_pinv_menu(state, bot, ui_cid, cid, tid, Some(mid)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if let Some(payload) = data.strip_prefix("db_pic_") {
        let p: Vec<&str> = payload.split(':').collect();
        if p.len() >= 4 {
            if let (Some(cid), Some(tid)) = (p[0].parse().ok(), p[1].parse().ok()) {
                let page = p[2].parse().unwrap_or(0);
                let cat_c = p[3].parse().unwrap_or(0);
                send_pinv_cat(state, bot, ui_cid, cid, tid, page, cat_c, Some(mid)).await;
            }
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if let Some(payload) = data.strip_prefix("db_pich_") {
        let p: Vec<&str> = payload.splitn(5, ':').collect();
        if p.len() == 5 {
            if let (Some(cid), Some(tid)) = (p[0].parse().ok(), p[1].parse().ok()) {
                let act = p[2];
                let page = p[3].parse().unwrap_or(0);
                if let Some(item_id) = get_item_by_ref(p[4]) {
                    if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                        let mut inv = d.get("inventory").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                        let mut biz = d.get("biz_levels").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                        let qty = inv.get(item_id).and_then(|v| v.as_i64()).unwrap_or(0);
                        let is_biz = find_item(item_id).is_some_and(|i| matches!(i.action, ItemAction::Business));
                        if act == "p" {
                            inv.insert(item_id.into(), json!(qty + 1));
                            if is_biz && !biz.contains_key(item_id) { biz.insert(item_id.into(), json!(1)); }
                            safe_answer(bot, cb, Some("➕ Количество увеличено!"), false).await;
                        } else if qty <= 0 {
                            safe_answer(bot, cb, Some("❌ Предмета уже 0 в инвентаре!"), true).await;
                            return true;
                        } else if qty == 1 {
                            inv.remove(item_id);
                            if is_biz { biz.remove(item_id); }
                            safe_answer(bot, cb, Some("➖ Количество уменьшено!"), false).await;
                        } else {
                            inv.insert(item_id.into(), json!(qty - 1));
                            safe_answer(bot, cb, Some("➖ Количество уменьшено!"), false).await;
                        }
                        let _ = state.user_mgr.update_user_field(cid, tid, "inventory", Value::Object(inv)).await;
                        let _ = state.user_mgr.update_user_field(cid, tid, "biz_levels", Value::Object(biz)).await;
                        let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
                        let cat_c = cat_to_index(find_item(item_id).map(|i| i.cat).unwrap_or("other"));
                        send_pinv_cat(state, bot, ui_cid, cid, tid, page, cat_c, Some(mid)).await;
                        return true;
                    }
                }
            }
        }
        safe_answer(bot, cb, Some("❌ Предмет не найден!"), true).await;
        return true;
    }
    if data.starts_with("db_pial_") || data.starts_with("db_picl_") {
        let give_all = data.starts_with("db_pial_");
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            let cat_c = parts.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
            let cat = index_to_cat(cat_c);
            if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                let mut inv = d.get("inventory").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                let mut biz = d.get("biz_levels").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                for it in ITEMS.iter().filter(|i| i.cat == cat) {
                    if give_all {
                        let prev = inv.get(it.id).and_then(|v| v.as_i64()).unwrap_or(0);
                        inv.insert(it.id.into(), json!(prev.max(1)));
                        if matches!(it.action, ItemAction::Business) && !biz.contains_key(it.id) {
                            biz.insert(it.id.into(), json!(1));
                        }
                    } else {
                        inv.remove(it.id);
                        biz.remove(it.id);
                    }
                }
                let _ = state.user_mgr.update_user_field(cid, tid, "inventory", Value::Object(inv)).await;
                let _ = state.user_mgr.update_user_field(cid, tid, "biz_levels", Value::Object(biz)).await;
                let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
                safe_answer(bot, cb, Some(if give_all { "✅ Выданы все предметы категории!" } else { "🧹 Категория очищена!" }), true).await;
                send_pinv_cat(state, bot, ui_cid, cid, tid, 0, cat_c, Some(mid)).await;
            }
        }
        return true;
    }
    if data.starts_with("db_pidtop5_") || data.starts_with("db_pidtop1_") {
        let top5_mode = data.starts_with("db_pidtop5_");
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            let list: &[&str] = if top5_mode {
                &["dictor_creation", "dictor_destruction", "dictor_sovereign", "dictor_godlike", "dictor_antigravity"]
            } else {
                &["dictor_antigravity"]
            };
            for did in list {
                let _ = state.user_mgr.add_item_to_inventory(cid, tid, did, 1, false).await;
            }
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            safe_answer(bot, cb, Some("✅ Дикторы выданы!"), true).await;
            send_pinv_cat(state, bot, ui_cid, cid, tid, 0, 4, Some(mid)).await;
        }
        return true;
    }
    if data.starts_with("db_pisr_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_admin_give_item_query".into(), chat_id: cid, target_user_id: Some(tid),
                menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_pim_{cid}_{tid}")).as_markup();
            safe_edit(bot, ui_cid, mid, "🔍 <b>Выдача предмета по ID / названию</b>\n\nВведите номер (1-70), ID или название предмета:".into(), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if let Some(payload) = data.strip_prefix("db_piq_") {
        let p: Vec<&str> = payload.split(':').collect();
        if p.len() >= 3 {
            if let (Some(cid), Some(tid), Some(item_id)) = (p[0].parse().ok(), p[1].parse().ok(), get_item_by_ref(p[2])) {
                let item_name = find_item(item_id).map(|i| i.name).unwrap_or(item_id);
                let cat_c = cat_to_index(find_item(item_id).map(|i| i.cat).unwrap_or("other"));
                set_fsm(state, ui_cid, uid, AdminFsmState {
                    step: "waiting_for_player_inv_qty".into(), chat_id: cid, target_user_id: Some(tid),
                    item_id: Some(item_id.into()), cat_code: cat_c, menu_message_id: Some(mid), ..Default::default()
                });
                let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_pic_{cid}:{tid}:0:{cat_c}")).as_markup();
                safe_edit(bot, ui_cid, mid, format!("🎒 <b>Изменение количества</b>\n\nПредмет: <b>{item_name}</b>\nВведите количество (0..1000):"), Some(kb)).await;
            }
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pia_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            if parts.get(4) == Some(&"clear") {
                if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                    let empty = Map::new();
                    let kept = preserve_protected_inventory(d.get("inventory").and_then(|v| v.as_object()).unwrap_or(&empty), false);
                    let _ = state.user_mgr.update_user_field(cid, tid, "inventory", Value::Object(kept)).await;
                    let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
                    safe_answer(bot, cb, Some("✅ Инвентарь очищен (коллекционные Дикторы сохранены)!"), true).await;
                    send_pinv_menu(state, bot, ui_cid, cid, tid, Some(mid)).await;
                }
            }
        }
        return true;
    }

    // ─── PRESTIGE / CARDS / QUARANTINE ───
    if data.starts_with("db_pprestige_menu_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let d = state.user_mgr.get_user_data(cid, tid, None, None).await.unwrap_or_else(|_| json!({}));
            let cur = get_user_prestige(&d);
            let (badge, name) = get_tier(cur).map(|t| (t.badge, t.name)).unwrap_or(("▫️", "Обыватель"));
            let mut kb = InlineKeyboardBuilder::new().button("▫️ Ранг 0 (Сброс)", format!("db_pprestige_set_{cid}_{tid}_0"));
            for t in PRESTIGE_TIERS {
                kb = kb.button(format!("{} Престиж {}", t.badge, t.roman), format!("db_pprestige_set_{cid}_{tid}_{}", t.level));
            }
            let markup = kb.button("⬅️ Назад к профилю", format!("db_pv_{cid}_{tid}")).adjust_rows(&[1, 2, 2, 2, 1]).as_markup();
            safe_edit(bot, ui_cid, mid, format!("🎖 <b>Управление Престижем игрока</b>\n\n👤 Игрок ID: <code>{tid}</code>\n🌟 Текущий ранг: <b>[{cur}/6] {badge} {name}</b>"), Some(markup)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pprestige_set_") {
        if let (Some(cid), Some(tid), Some(lvl)) = (cb_i64(&parts, 3), cb_i64(&parts, 4), cb_i64(&parts, 5)) {
            let _ = state.user_mgr.update_user_field(cid, tid, "prestige_level", json!(lvl)).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            safe_answer(bot, cb, Some(&format!("✅ Установлен Престиж {lvl}!")), true).await;
            let next_cb = format!("db_pprestige_menu_{cid}_{tid}");
            let _ = Box::pin(try_handle_callback(state, bot, cb, msg, &next_cb)).await;
        }
        return true;
    }
    if let Some(payload) = data.strip_prefix("db_pcards_menu_") {
        if payload.contains(':') {
            let p: Vec<&str> = payload.split(':').collect();
            if p.len() >= 2 {
                if let (Some(cid), Some(tid)) = (p[0].parse().ok(), p[1].parse().ok()) {
                    let page = p.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
                    send_cards_menu(state, bot, ui_cid, cid, tid, page, Some(mid)).await;
                }
            }
        } else if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            send_cards_menu(state, bot, ui_cid, cid, tid, 0, Some(mid)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if let Some(payload) = data.strip_prefix("db_pcard_ch_") {
        let p: Vec<&str> = payload.splitn(5, ':').collect();
        if p.len() == 5 {
            if let (Some(cid), Some(tid)) = (p[0].parse().ok(), p[1].parse().ok()) {
                let act = p[2];
                let page = p[3].parse().unwrap_or(0);
                let card_id = p[4];
                if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                    let mut cards = d.get("meme_cards").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                    let cur = cards.get(card_id).and_then(|v| v.as_i64()).unwrap_or(0);
                    if act == "p" {
                        cards.insert(card_id.into(), json!(cur + 1));
                    } else if cur <= 1 {
                        cards.remove(card_id);
                    } else {
                        cards.insert(card_id.into(), json!(cur - 1));
                    }
                    let _ = state.user_mgr.update_user_field(cid, tid, "meme_cards", Value::Object(cards)).await;
                    let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
                    send_cards_menu(state, bot, ui_cid, cid, tid, page, Some(mid)).await;
                }
            }
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pcard_all_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let existing = state
                .user_mgr
                .get_user_data(cid, tid, None, None)
                .await
                .ok()
                .and_then(|d| d.get("meme_cards").and_then(|v| v.as_object()).cloned())
                .unwrap_or_default();
            let mut m = Map::new();
            for k in &catalog().sorted_keys {
                let prev = existing.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
                m.insert(k.clone(), json!(prev.max(1)));
            }
            let _ = state.user_mgr.update_user_field(cid, tid, "meme_cards", Value::Object(m)).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            safe_answer(bot, cb, Some("✅ Выданы все карточки по 1 шт.!"), true).await;
            send_cards_menu(state, bot, ui_cid, cid, tid, 0, Some(mid)).await;
        }
        return true;
    }
    if data.starts_with("db_pquarantine_menu_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let d = state.user_mgr.get_user_data(cid, tid, None, None).await.unwrap_or_else(|_| json!({}));
            let q = kazik_db::user_manager::get_unsettled_transfers_24h(&d);
            let kb = InlineKeyboardBuilder::new()
                .button("🧹 Снять карантин (разрешить Престиж)", format!("db_pquarantine_clear_{cid}_{tid}"))
                .button("⬅️ Назад к профилю", format!("db_pv_{cid}_{tid}"))
                .adjust(1).as_markup();
            safe_edit(bot, ui_cid, mid, format!("🛡 <b>Управление карантином переводов</b>\n\n👤 Игрок ID: <code>{tid}</code>\n⏳ На карантине: <b>{}</b> сыр.", fmt_money(q)), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pquarantine_clear_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let _ = state.user_mgr.update_user_field(cid, tid, "unsettled_transfers", json!([])).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            safe_answer(bot, cb, Some("✅ Карантин полностью снят!"), true).await;
            let _ = Box::pin(try_handle_callback(state, bot, cb, msg, &format!("db_pquarantine_menu_{cid}_{tid}"))).await;
        }
        return true;
    }

    // ─── REP / ESCORT / ROLE / PETS / SKILLS / DEBTS / EXECUTE / FSM / MUTE ───
    if data.starts_with("db_prep_prompt_") || data.starts_with("db_pesc_prompt_") || data.starts_with("db_prole_prompt_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let (step, text) = if data.starts_with("db_prep_prompt_") {
                ("waiting_for_player_reputation", "📈 <b>Изменение репутации</b>\n\nВведите целое число:")
            } else if data.starts_with("db_pesc_prompt_") {
                ("waiting_for_player_escort", "🔞 <b>Изменение счётчика</b>\n\nВведите неотрицательное число:")
            } else {
                ("waiting_for_player_role", "🎭 <b>Изменение роли</b>\n\nВведите название роли (или <code>none</code> для удаления):")
            };
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: step.into(), chat_id: cid, target_user_id: Some(tid), menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_pv_{cid}_{tid}")).as_markup();
            safe_edit(bot, ui_cid, mid, text.into(), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_ppet_menu_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let d = state.user_mgr.get_user_data(cid, tid, None, None).await.unwrap_or_else(|_| json!({}));
            let pet_txt = if let Some(p) = d.get("pet").and_then(|v| v.as_object()) {
                let pid = p.get("id").and_then(|v| v.as_str()).unwrap_or("");
                PETS_SHOP.iter().find(|s| s.id == pid).map(|s| s.name).unwrap_or(pid).to_string()
            } else { "Нет питомца".into() };
            let mut kb = InlineKeyboardBuilder::new();
            for p in PETS_SHOP {
                kb = kb.button(format!("🐾 Выдать: {}", p.name), format!("db_ppet_act_{cid}_{tid}_set_{}", p.id));
            }
            let markup = kb
                .button("🍗 Покормить питомца", format!("db_ppet_act_{cid}_{tid}_feed"))
                .button("🗑 Убрать питомца", format!("db_ppet_act_{cid}_{tid}_remove"))
                .button("⬅️ Назад к профилю", format!("db_pv_{cid}_{tid}"))
                .adjust_rows(&[2, 2, 2, 1, 1, 1])
                .as_markup();
            safe_edit(bot, ui_cid, mid, format!("🐾 <b>Управление питомцем</b>\n\n👤 Игрок ID: <code>{tid}</code>\n🐾 Питомец: <b>{pet_txt}</b>"), Some(markup)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_ppet_act_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let act = parts.get(5).copied().unwrap_or("");
            if act == "remove" {
                let _ = state.user_mgr.update_user_field(cid, tid, "pet", Value::Null).await;
                safe_answer(bot, cb, Some("🐾 Питомец убран."), true).await;
            } else if act == "feed" {
                if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                    if let Some(mut p) = d.get("pet").and_then(|v| v.as_object()).cloned() {
                        p.insert("last_fed".into(), json!(now_secs() as i64));
                        let _ = state.user_mgr.update_user_field(cid, tid, "pet", Value::Object(p)).await;
                        safe_answer(bot, cb, Some("🍗 Питомец сыт и доволен!"), true).await;
                    } else {
                        safe_answer(bot, cb, Some("❌ У игрока нет питомца!"), true).await;
                        return true;
                    }
                }
            } else if act == "set" && parts.len() > 6 {
                let pid = parts[6..].join("_");
                let _ = state.user_mgr.update_user_field(cid, tid, "pet", json!({"id": pid, "last_fed": now_secs() as i64})).await;
                safe_answer(bot, cb, Some("✅ Питомец выдан!"), true).await;
            }
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            let _ = Box::pin(try_handle_callback(state, bot, cb, msg, &format!("db_ppet_menu_{cid}_{tid}"))).await;
        }
        return true;
    }
    if data.starts_with("db_pskills_menu_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let d = state.user_mgr.get_user_data(cid, tid, None, None).await.unwrap_or_else(|_| json!({}));
            let sk = d.get("skills").and_then(|v| v.as_object());
            let mut text = format!("🎯 <b>Управление навыками</b>\n\n👤 Игрок ID: <code>{tid}</code>\n\n");
            let mut kb = InlineKeyboardBuilder::new();
            for s in SKILLS {
                let lvl = sk.and_then(|m| m.get(s.id)).and_then(|v| v.as_i64()).unwrap_or(0);
                text.push_str(&format!("{}: <b>{lvl}/5</b>\n<i>{}</i>\n\n", s.name, s.desc));
                kb = kb
                    .button(format!("➖ {}", s.name), format!("db_psc_{cid}_{tid}_{}_m", s.id))
                    .button(format!("➕ {}", s.name), format!("db_psc_{cid}_{tid}_{}_p", s.id));
            }
            let markup = kb.button("⬅️ Назад к профилю", format!("db_pv_{cid}_{tid}")).adjust_rows(&[2, 2, 2, 1]).as_markup();
            safe_edit(bot, ui_cid, mid, text, Some(markup)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_psc_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 2), cb_i64(&parts, 3)) {
            let sk_id = parts.get(4).copied().unwrap_or("");
            let act = parts.get(5).copied().unwrap_or("p");
            if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                let mut skills = d.get("skills").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                let cur = skills.get(sk_id).and_then(|v| v.as_i64()).unwrap_or(0);
                if act == "p" {
                    if cur >= 5 {
                        safe_answer(bot, cb, Some("❌ Навык уже на максимуме (5)!"), true).await;
                        return true;
                    }
                    skills.insert(sk_id.into(), json!(cur + 1));
                    safe_answer(bot, cb, Some("✅ Уровень навыка повышен!"), true).await;
                } else {
                    if cur <= 0 {
                        safe_answer(bot, cb, Some("❌ Уровень навыка уже 0!"), true).await;
                        return true;
                    }
                    skills.insert(sk_id.into(), json!(cur - 1));
                    safe_answer(bot, cb, Some("✅ Уровень навыка понижен!"), true).await;
                }
                let _ = state.user_mgr.update_user_field(cid, tid, "skills", Value::Object(skills)).await;
                let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
                let _ = Box::pin(try_handle_callback(state, bot, cb, msg, &format!("db_pskills_menu_{cid}_{tid}"))).await;
            }
        }
        return true;
    }
    if data.starts_with("db_pdebts_menu_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            send_debts_menu(state, bot, ui_cid, uid, cid, tid, Some(mid)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pdebts_del_") {
        if let (Some(cid), Some(tid), Some(idx)) = (cb_i64(&parts, 3), cb_i64(&parts, 4), cb_i64(&parts, 5)) {
            if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                let mut debts = d.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                let keys: Vec<String> = state.admin_fsm.get(&(ui_cid, uid))
                    .map(|f| f.debt_keys.clone())
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| debts.keys().cloned().collect());
                if let Some(k) = keys.get(idx as usize) {
                    debts.remove(k);
                    let _ = state.user_mgr.update_user_field(cid, tid, "debts", Value::Object(debts)).await;
                    let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
                    safe_answer(bot, cb, Some("✅ Долг списан!"), true).await;
                }
                send_debts_menu(state, bot, ui_cid, uid, cid, tid, Some(mid)).await;
            }
        }
        return true;
    }
    if data.starts_with("db_pdebts_clear_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let _ = state.user_mgr.update_user_field(cid, tid, "debts", json!({})).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            safe_answer(bot, cb, Some("🧹 Все долги прощены!"), true).await;
            send_debts_menu(state, bot, ui_cid, uid, cid, tid, Some(mid)).await;
        }
        return true;
    }
    if data.starts_with("db_pdebts_add_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let banks = state.db.list_collection(&format!("chats/{cid}/banks")).await.unwrap_or_default();
            let mut kb = InlineKeyboardBuilder::new();
            for (bid, bd) in banks {
                let bname = bd.get("name").and_then(|v| v.as_str()).unwrap_or("Банк");
                kb = kb.button(format!("🏦 {bname}"), format!("db_pdebts_cbank_{cid}_{tid}_{bid}"));
            }
            let markup = kb.button("❌ Отмена", format!("db_pdebts_menu_{cid}_{tid}")).adjust(1).as_markup();
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_debt_creditor".into(), chat_id: cid, target_user_id: Some(tid),
                menu_message_id: Some(mid), ..Default::default()
            });
            safe_edit(bot, ui_cid, mid, "➕ <b>Добавление долга игроку</b>\n\nВыберите банк-кредитор или введите ID игрока-кредитора:".into(), Some(markup)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pdebts_cbank_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let banker_id = parts.get(5).copied().unwrap_or("");
            let bname = get_bank_info(state, cid, banker_id).await
                .and_then(|b| b.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .unwrap_or_else(|| "Банк".into());
            let dkey = format!("bank_{banker_id}_0_0_0");
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_debt_amount".into(), chat_id: cid, target_user_id: Some(tid),
                creditor_key: Some(dkey), creditor_name: Some(bname.clone()), menu_message_id: Some(mid),
                ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_pdebts_menu_{cid}_{tid}")).as_markup();
            safe_edit(bot, ui_cid, mid, format!("💰 <b>Выдача долга</b>\nКредитор (Банк): <b>{}</b>\n\nВведите сумму долга:", escape_html(&bname)), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pexecute_ask_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let kb = InlineKeyboardBuilder::new()
                .button("💀 Только казнь (Визуальная)", format!("db_pexecute_do_{cid}_{tid}_visual"))
                .button("🔨 Казнить + Забанить в боте", format!("db_pexecute_do_{cid}_{tid}_botban"))
                .button("🚨 Казнить + Забанить везде", format!("db_pexecute_do_{cid}_{tid}_fullban"))
                .button("❌ Отмена", format!("db_pv_{cid}_{tid}"))
                .adjust(1).as_markup();
            arm_confirmation(state, ui_cid, uid, &kb);
            safe_edit(bot, ui_cid, mid, format!("⚔️ <b>ВЫСШАЯ МЕРА НАКАЗАНИЯ (Казнь)</b>\n\nКазнить игрока ID <code>{tid}</code>?"), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pexecute_do_") {
        if !consume_confirmation(state, ui_cid, uid, data) {
            safe_answer(bot, cb, Some("Подтверждение устарело."), true).await;
            return true;
        }
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let mode = parts.get(5).copied().unwrap_or("visual");
            let d = state.user_mgr.get_user_data(cid, tid, None, None).await.unwrap_or_else(|_| json!({}));
            let tname = d.get("full_name").and_then(|v| v.as_str()).unwrap_or("Грешник");
            let caption = make_execution_caption(tid, tname);
            let p = execution_asset_path(state);
            if Path::new(&p).exists() {
                if let Ok(raw) = tokio::fs::read(&p).await {
                    if bot.send_photo(cid, "execution.png", Bytes::from(raw), Some(&caption), None).await.is_err() {
                        let _ = bot.send_html(cid, caption).await;
                    }
                }
            } else if bot.send_photo_url(cid, "https://i.imgur.com/8Qp4S3q.png", Some(&caption), None).await.is_err() {
                let _ = bot.send_html(cid, caption).await;
            }
            if matches!(mode, "botban" | "fullban") {
                let _ = state.user_mgr.update_user_field(cid, tid, "is_banned", json!(true)).await;
                let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            }
            if mode == "fullban" {
                let _ = bot.ban_chat_member(cid, tid, None).await;
            }
            safe_answer(bot, cb, Some("Казнь приведена в исполнение!"), true).await;
            show_player_details_screen(state, bot, ui_cid, uid, cid, tid, Some(mid)).await;
        }
        return true;
    }
    if data.starts_with("db_pfsm_reset_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            clear_fsm(state, cid, tid);
            safe_answer(bot, cb, Some("🔄 FSM игрока в выбранном чате сброшено!"), true).await;
            show_player_details_screen(state, bot, ui_cid, uid, cid, tid, Some(mid)).await;
        }
        return true;
    }
    if data.starts_with("db_pmute_menu_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let kb = InlineKeyboardBuilder::new()
                .button("⏳ 15 минут", format!("db_pmute_act_{cid}_{tid}_15"))
                .button("⏳ 1 час", format!("db_pmute_act_{cid}_{tid}_60"))
                .button("⏳ 1 день", format!("db_pmute_act_{cid}_{tid}_1440"))
                .button("⏳ 7 дней", format!("db_pmute_act_{cid}_{tid}_10080"))
                .button("🔊 Снять мут", format!("db_pmute_act_{cid}_{tid}_unmute"))
                .button("⬅️ Назад к профилю", format!("db_pv_{cid}_{tid}"))
                .adjust_rows(&[2, 2, 1, 1]).as_markup();
            safe_edit(bot, ui_cid, mid, format!("🔇 <b>Управление мутом</b>\n\n👤 Игрок ID: <code>{tid}</code>\n🏢 Чат: <code>{cid}</code>\n\nВыберите длительность:"), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_pmute_act_") {
        if let (Some(cid), Some(tid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4)) {
            let dur = parts.get(5).copied().unwrap_or("unmute");
            if dur == "unmute" {
                let perms = ChatPermissions {
                    can_send_messages: Some(true), can_send_audios: Some(true),
                    can_send_documents: Some(true), can_send_photos: Some(true),
                    can_send_videos: Some(true), can_send_video_notes: Some(true),
                    can_send_voice_notes: Some(true), can_send_polls: Some(true),
                    can_send_other_messages: Some(true), can_add_web_page_previews: Some(true),
                };
                match bot.restrict_chat_member(cid, tid, perms, None).await {
                    Ok(_) => safe_answer(bot, cb, Some("🔊 Мут снят!"), true).await,
                    Err(e) => safe_answer(bot, cb, Some(&format!("❌ Ошибка: {e}")), true).await,
                }
            } else if let Some(mins) = parse_int(dur, false, Some(1), Some(525600)) {
                let until = (now_secs() as i64) + mins * 60;
                let perms = ChatPermissions { can_send_messages: Some(false), ..Default::default() };
                match bot.restrict_chat_member(cid, tid, perms, Some(until)).await {
                    Ok(_) => {
                        safe_answer(bot, cb, Some(&format!("🔇 Игрок замучен на {mins} мин!")), true).await;
                        log_action(state, format!("🔇 <b>Мут (Панель):</b> {} замутил {tid} на {mins} мин. в чате {cid}", cb.from.full_name()));
                    }
                    Err(e) => safe_answer(bot, cb, Some(&format!("❌ Ошибка: {e}")), true).await,
                }
            }
            let _ = Box::pin(try_handle_callback(state, bot, cb, msg, &format!("db_pmute_menu_{cid}_{tid}"))).await;
        }
        return true;
    }

    false
}

pub async fn try_handle_fsm(
    state: &Arc<AppState>,
    bot: &BotClient,
    message: &Message,
    fsm: &AdminFsmState,
) -> bool {
    let Some(user) = &message.from else { return false };
    let ui_cid = message.chat.id;
    let uid = user.id;
    let cid = fsm.chat_id;
    let txt = message.content_text().trim();
    let mid = fsm.menu_message_id;

    match fsm.step.as_str() {
        "waiting_for_bank_capital" => {
            let Some(bid) = fsm.banker_id else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(val) = parse_int(txt, false, Some(0), None) else {
                let _ = bot.send_html(ui_cid, "❌ Введите положительное целое число или напишите 'отмена'.").await;
                return true;
            };
            let mut m = Map::new(); m.insert("capital".into(), json!(val));
            let _ = create_or_update_bank(state, cid, bid, m).await;
            invalidate_bank_cache(state, cid, Some(bid), None);
            clear_fsm(state, ui_cid, uid);
            show_bank_detail_screen(state, bot, ui_cid, uid, cid, bid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_bank_rate" => {
            let Some(bid) = fsm.banker_id else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(rate) = parse_float(txt, Some(MIN_DEPOSIT_RATE), Some(MAX_DEPOSIT_RATE)) else {
                let _ = bot.send_html(ui_cid, format!("❌ Введите число от {MIN_DEPOSIT_RATE} до {MAX_DEPOSIT_RATE}:")).await;
                return true;
            };
            let mut m = Map::new(); m.insert("deposit_rate".into(), json!(rate));
            let _ = create_or_update_bank(state, cid, bid, m).await;
            invalidate_bank_cache(state, cid, Some(bid), None);
            clear_fsm(state, ui_cid, uid);
            show_bank_detail_screen(state, bot, ui_cid, uid, cid, bid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_bank_new_owner" => {
            let Some(old_bid) = fsm.banker_id else { clear_fsm(state, ui_cid, uid); return true; };
            let Some((new_uid, t_data)) = state.user_mgr.get_user_by_username_or_id(cid, txt).await else {
                let _ = bot.send_html(ui_cid, "❌ Пользователь не найден в базе. Введите другой ID или @username:").await;
                return true;
            };
            if new_uid == old_bid {
                let _ = bot.send_html(ui_cid, "❌ Этот пользователь уже владелец банка.").await;
                return true;
            }
            if let Some(ex) = get_bank_info(state, cid, &new_uid.to_string()).await {
                let _ = bot.send_html(ui_cid, format!("❌ У пользователя уже есть банк: <b>{}</b>.", escape_html(ex.get("name").and_then(|v| v.as_str()).unwrap_or("")))).await;
                return true;
            }
            if let Some(mut bdata) = state.db.get_doc(&format!("chats/{cid}/banks/{old_bid}")).await.ok().flatten() {
                let tname = t_data.get("full_name").and_then(|v| v.as_str()).unwrap_or("Игрок");
                bdata["banker_name"] = json!(tname);
                bdata["banker_id"] = json!(new_uid);
                let bname = bdata.get("name").and_then(|v| v.as_str()).map(str::to_string);
                let _ = state.db.set_doc(&format!("chats/{cid}/banks/{new_uid}"), bdata, false).await;
                let _ = state.db.delete_doc(&format!("chats/{cid}/banks/{old_bid}")).await;
                // Migrate all depositors referencing old_bid to new_uid
                let old_bid_s = old_bid.to_string();
                for (duid_s, ud) in state.db.list_collection(&format!("chats/{cid}/users")).await.unwrap_or_default() {
                    let bn = ud.get("bank_name").and_then(|v| {
                        v.as_i64()
                            .map(|n| n.to_string())
                            .or_else(|| v.as_str().map(str::to_string))
                    });
                    if bn.as_deref() == Some(old_bid_s.as_str()) {
                        if let Ok(duid) = duid_s.parse::<i64>() {
                            let _ = state.user_mgr.update_user_field(cid, duid, "bank_name", json!(new_uid)).await;
                        }
                    }
                }
                let _ = state.user_mgr.update_user_field(cid, new_uid, "is_banker", json!(true)).await;
                let _ = state.user_mgr.update_user_field(cid, old_bid, "is_banker", json!(false)).await;
                invalidate_bank_cache(state, cid, Some(old_bid), bname.as_deref());
                invalidate_bank_cache(state, cid, Some(new_uid), bname.as_deref());
                let _ = bot.send_html(ui_cid, format!("✅ Владелец банка изменён на <b>{}</b>!", escape_html(tname))).await;
                clear_fsm(state, ui_cid, uid);
                show_bank_detail_screen(state, bot, ui_cid, uid, cid, new_uid, mid).await;
                let _ = bot.delete_message(ui_cid, message.message_id).await;
            }
            true
        }
        "waiting_for_bank_create_user" => {
            let Some((tid, tdata)) = state.user_mgr.get_user_by_username_or_id(cid, txt).await else {
                let _ = bot.send_html(ui_cid, "❌ Игрок не найден в базе чата. Попробуйте ещё раз:").await;
                return true;
            };
            if get_bank_info(state, cid, &tid.to_string()).await.is_some() {
                let _ = bot.send_html(ui_cid, "❌ У пользователя уже есть банк!").await;
                return true;
            }
            let tname = tdata.get("full_name").and_then(|v| v.as_str()).unwrap_or("Банкир").to_string();
            let mut next = fsm.clone();
            next.step = "waiting_for_bank_create_name".into();
            next.target_user_id = Some(tid);
            next.target_name = Some(tname.clone());
            set_fsm(state, ui_cid, uid, next);
            let _ = bot.send_html(ui_cid, format!("➕ <b>Назначение банкира: {}</b>\n\nШаг 2: Введите НАЗВАНИЕ для нового банка:", escape_html(&tname))).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_bank_create_name" => {
            let Some(tid) = fsm.target_user_id else { clear_fsm(state, ui_cid, uid); return true; };
            let bname: String = txt.chars().take(60).collect();
            if bname.chars().count() < 2 {
                let _ = bot.send_html(ui_cid, "❌ Название банка должно содержать минимум 2 символа:").await;
                return true;
            }
            let _ = state.user_mgr.update_user_field(cid, tid, "is_banker", json!(true)).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            let mut m = Map::new();
            m.insert("name".into(), json!(bname));
            m.insert("capital".into(), json!(0));
            m.insert("banker_name".into(), json!(fsm.target_name.as_deref().unwrap_or("Банкир")));
            m.insert("deposit_rate".into(), json!(DEFAULT_DEPOSIT_RATE));
            let _ = create_or_update_bank(state, cid, tid, m).await;
            invalidate_bank_cache(state, cid, Some(tid), Some(&bname));
            let _ = bot.send_html(ui_cid, format!("🏛 Банк <b>\"{}\"</b> создан, банкир назначен!", escape_html(&bname))).await;
            clear_fsm(state, ui_cid, uid);
            show_bank_detail_screen(state, bot, ui_cid, uid, cid, tid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_player_search" => {
            let Some((tid, _)) = state.user_mgr.get_user_by_username_or_id(cid, txt).await else {
                let _ = bot.send_html(ui_cid, "❌ Игрок не найден в базе чата. Попробуйте ещё раз:").await;
                return true;
            };
            clear_fsm(state, ui_cid, uid);
            show_player_details_screen(state, bot, ui_cid, uid, cid, tid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_player_money_add" => {
            let Some(tid) = fsm.target_user_id else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(val) = parse_int(txt, true, None, None) else {
                let _ = bot.send_html(ui_cid, "❌ Сумма должна быть целым числом:").await;
                return true;
            };
            if matches!(state.user_mgr.update_user_balance(cid, tid, val, Some(0)).await, Ok(Some(_))) {
                let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
                let _ = bot.send_html(ui_cid, format!("✅ Баланс изменён на {val:+} сыроежек.")).await;
                clear_fsm(state, ui_cid, uid);
                show_player_details_screen(state, bot, ui_cid, uid, cid, tid, mid).await;
                let _ = bot.delete_message(ui_cid, message.message_id).await;
            } else {
                let _ = bot.send_html(ui_cid, "Недостаточно средств для такого списания.").await;
            }
            true
        }
        "waiting_for_player_money_set" => {
            let Some(tid) = fsm.target_user_id else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(val) = parse_int(txt, false, Some(0), None) else {
                let _ = bot.send_html(ui_cid, "❌ Введите корректное положительное число:").await;
                return true;
            };
            let _ = state.user_mgr.update_user_field(cid, tid, "balance", json!(val)).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            let _ = bot.send_html(ui_cid, format!("✅ Установлен баланс: {} сыроежек.", fmt_money(val))).await;
            clear_fsm(state, ui_cid, uid);
            show_player_details_screen(state, bot, ui_cid, uid, cid, tid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_admin_give_item_query" => {
            let Some(_tid) = fsm.target_user_id else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(item_id) = resolve_item_id(txt) else {
                let _ = bot.send_html(ui_cid, format!("❌ Предмет <code>{}</code> не найден.", escape_html(txt))).await;
                return true;
            };
            let item_name = find_item(item_id).map(|i| i.name).unwrap_or(item_id);
            let mut next = fsm.clone();
            next.step = "waiting_for_admin_give_item_qty".into();
            next.item_id = Some(item_id.into());
            set_fsm(state, ui_cid, uid, next);
            let _ = bot.send_html(ui_cid, format!("✅ <b>Найден предмет:</b> {item_name} (<code>{item_id}</code>)\n\nВведите количество (0..1000):")).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_admin_give_item_qty" | "waiting_for_player_inv_qty" => {
            let is_cat_edit = fsm.step == "waiting_for_player_inv_qty";
            let (Some(tid), Some(item_id)) = (fsm.target_user_id, fsm.item_id.as_deref()) else {
                clear_fsm(state, ui_cid, uid);
                return true;
            };
            let Some(val) = parse_int(txt, false, Some(0), Some(1000)) else {
                let _ = bot.send_html(ui_cid, "❌ Количество — целое число от 0 до 1000:").await;
                return true;
            };
            if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                let mut inv = d.get("inventory").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                let mut biz = d.get("biz_levels").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                let is_biz = find_item(item_id).is_some_and(|i| matches!(i.action, ItemAction::Business));
                if val == 0 {
                    inv.remove(item_id);
                    biz.remove(item_id);
                } else {
                    inv.insert(item_id.into(), json!(val));
                    if is_biz && !biz.contains_key(item_id) { biz.insert(item_id.into(), json!(1)); }
                }
                let _ = state.user_mgr.update_user_field(cid, tid, "inventory", Value::Object(inv)).await;
                let _ = state.user_mgr.update_user_field(cid, tid, "biz_levels", Value::Object(biz)).await;
                let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            }
            let item_name = find_item(item_id).map(|i| i.name).unwrap_or(item_id);
            let _ = bot.send_html(ui_cid, format!("✅ Количество предмета <b>{item_name}</b> установлено в <b>{val} шт.</b>")).await;
            clear_fsm(state, ui_cid, uid);
            if is_cat_edit {
                send_pinv_cat(state, bot, ui_cid, cid, tid, 0, fsm.cat_code, mid).await;
            } else {
                send_pinv_menu(state, bot, ui_cid, cid, tid, mid).await;
            }
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_player_reputation" => {
            let Some(tid) = fsm.target_user_id else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(val) = parse_int(txt, true, None, None) else {
                let _ = bot.send_html(ui_cid, "❌ Репутация — целое число:").await;
                return true;
            };
            let _ = state.user_mgr.update_user_field(cid, tid, "reputation", json!(val)).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            let _ = bot.send_html(ui_cid, format!("✅ Репутация установлена в {val}.")).await;
            clear_fsm(state, ui_cid, uid);
            show_player_details_screen(state, bot, ui_cid, uid, cid, tid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_player_escort" => {
            let Some(tid) = fsm.target_user_id else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(val) = parse_int(txt, false, Some(0), None) else {
                let _ = bot.send_html(ui_cid, "❌ Введите неотрицательное целое число:").await;
                return true;
            };
            let _ = state.user_mgr.update_user_field(cid, tid, "escort_count", json!(val)).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            let _ = bot.send_html(ui_cid, format!("✅ Счётчик установлен в {val}.")).await;
            clear_fsm(state, ui_cid, uid);
            show_player_details_screen(state, bot, ui_cid, uid, cid, tid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_player_role" => {
            let Some(tid) = fsm.target_user_id else { clear_fsm(state, ui_cid, uid); return true; };
            let low = txt.to_lowercase();
            let clear = matches!(low.as_str(), "none" | "отмена" | "clear" | "сбросить" | "удалить");
            if !clear && (low.contains("создатель") || low.contains("creator")) && !state.config.creator_ids.contains(&tid) {
                let _ = bot.send_html(ui_cid, "❌ Роль 'Создатель' доступна только разработчикам бота.").await;
                clear_fsm(state, ui_cid, uid);
                return true;
            }
            let r_val = if clear { Value::Null } else { json!(txt) };
            let _ = state.user_mgr.update_user_field(cid, tid, "custom_role", r_val).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            let msg_txt = if clear { "❌ Особая роль удалена.".into() } else { format!("✅ Роль установлена в: <b>{}</b>.", escape_html(txt)) };
            let _ = bot.send_html(ui_cid, msg_txt).await;
            clear_fsm(state, ui_cid, uid);
            show_player_details_screen(state, bot, ui_cid, uid, cid, tid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_debt_creditor" => {
            let Some(tid) = fsm.target_user_id else { clear_fsm(state, ui_cid, uid); return true; };
            let Some((cred_id, c_data)) = state.user_mgr.get_user_by_username_or_id(cid, txt).await else {
                let _ = bot.send_html(ui_cid, "❌ Кредитор не найден в базе. Попробуйте ещё раз:").await;
                return true;
            };
            if cred_id == tid {
                let _ = bot.send_html(ui_cid, "❌ Нельзя выдать долг самому себе!").await;
                return true;
            }
            let cname = c_data.get("full_name").and_then(|v| v.as_str()).unwrap_or("Игрок").to_string();
            let mut next = fsm.clone();
            next.step = "waiting_for_debt_amount".into();
            next.creditor_key = Some(cred_id.to_string());
            next.creditor_name = Some(cname.clone());
            set_fsm(state, ui_cid, uid, next);
            let _ = bot.send_html(ui_cid, format!("💰 <b>Выдача долга</b>\nКредитор: <b>{}</b>\n\nВведите сумму долга:", escape_html(&cname))).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_debt_amount" => {
            let Some(tid) = fsm.target_user_id else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(ckey) = &fsm.creditor_key else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(amt) = parse_int(txt, false, Some(1), None) else {
                let _ = bot.send_html(ui_cid, "❌ Сумма — целое число больше нуля:").await;
                return true;
            };
            if let Ok(d) = state.user_mgr.get_user_data(cid, tid, None, None).await {
                let mut debts = d.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                let prev = debts.get(ckey).and_then(|v| v.as_i64()).unwrap_or(0);
                debts.insert(ckey.clone(), json!(prev + amt));
                let _ = state.user_mgr.update_user_field(cid, tid, "debts", Value::Object(debts)).await;
                let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            }
            let _ = bot.send_html(ui_cid, format!("✅ Добавлен долг кредитору <b>{}</b> на {} сыр.", escape_html(fsm.creditor_name.as_deref().unwrap_or("")), fmt_money(amt))).await;
            clear_fsm(state, ui_cid, uid);
            show_player_details_screen(state, bot, ui_cid, uid, cid, tid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        _ => false,
    }
}
