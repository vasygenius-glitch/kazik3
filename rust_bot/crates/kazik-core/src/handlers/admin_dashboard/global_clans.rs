use std::sync::Arc;
use std::time::Duration;

use kazik_db::user_manager::now_secs;
use kazik_tg::{BotClient, CallbackQuery, InlineKeyboardBuilder, Message};
use rand::Rng;
use serde_json::{json, Map, Value};

use crate::backup_system::{backup_database, decode_backup, restore_database};
use crate::escape::escape_html;
use crate::handlers::crypto::{get_all_coins, get_all_coins_locked, save_coins_locked};
use crate::lock_system::{get_locked_chats, toggle_lock};
use crate::shop_catalog::preserve_protected_inventory;
use crate::spy::{get_spy_chats, toggle_spy};
use crate::state::{AdminFsmState, AppState};
use crate::utils::check_maintenance;

use super::{
    arm_confirmation, cb_i64, clear_fsm, consume_confirmation, fmt_chance, fmt_money, parse_int,
    safe_answer, safe_edit, send_or_edit_screen, set_fsm, show_chat_select_screen,
    show_group_main_screen, split_cb, GAMES_CHANCE_LIST,
};

fn clan_hash(name: &str) -> String {
    let hex = format!("{:x}", md5::compute(name.as_bytes()));
    hex.chars().take(16).collect()
}

async fn find_clan_by_hash(state: &AppState, chat_id: i64, target_hash: &str) -> Option<String> {
    for (name, _) in state
        .db
        .list_collection(&format!("chats/{chat_id}/clans"))
        .await
        .unwrap_or_default()
    {
        if clan_hash(&name) == target_hash {
            return Some(name);
        }
    }
    None
}

async fn parse_clan_cb(
    state: &AppState,
    data: &str,
) -> Option<(i64, String, Option<i64>)> {
    let parts: Vec<&str> = data.split('_').collect();
    if parts.len() < 4 {
        return None;
    }
    for prefix in [
        "db_clan_view_",
        "db_clan_treasury_",
        "db_clan_leader_",
        "db_clan_dask_",
        "db_clan_dconf_",
        "db_clan_mlist_",
    ] {
        if data.starts_with(prefix) && parts.len() >= 5 {
            let cid = parts[3].parse::<i64>().ok()?;
            let hash = parts[4];
            let name = find_clan_by_hash(state, cid, hash)
                .await
                .unwrap_or_else(|| parts[4..].join("_"));
            return Some((cid, name, None));
        }
    }
    for prefix in [
        "db_clan_del_ask_",
        "db_clan_del_confirm_",
        "db_clan_members_list_",
    ] {
        if data.starts_with(prefix) && parts.len() >= 6 {
            let cid = parts[4].parse::<i64>().ok()?;
            return Some((cid, parts[5..].join("_"), None));
        }
    }
    for prefix in [
        "db_clan_mem_",
        "db_clan_prom_",
        "db_clan_dem_",
        "db_clan_kck_",
        "db_clan_ltr_",
    ] {
        if data.starts_with(prefix) && parts.len() >= 6 {
            let cid = parts[3].parse::<i64>().ok()?;
            let mid = parts[4].parse::<i64>().ok()?;
            let hash = parts[5];
            let name = find_clan_by_hash(state, cid, hash)
                .await
                .unwrap_or_else(|| parts[5..].join("_"));
            return Some((cid, name, Some(mid)));
        }
    }
    for prefix in [
        "db_clan_member_",
        "db_clan_promote_",
        "db_clan_demote_",
        "db_clan_kick_",
        "db_clan_leadtransfer_",
    ] {
        if data.starts_with(prefix) && parts.len() >= 6 {
            let cid = parts[3].parse::<i64>().ok()?;
            let mid = parts.last()?.parse::<i64>().ok()?;
            let name = parts[4..parts.len() - 1].join("_");
            return Some((cid, name, Some(mid)));
        }
    }
    None
}

async fn send_group_settings(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    edit_mid: Option<i64>,
) {
    let spy = get_spy_chats(state).await;
    let locked = get_locked_chats(state).await;
    let spy_status = if spy.contains(&chat_id) { "👁 ВКЛЮЧЕН" } else { "🙈 Выключен" };
    let lock_status = if locked.contains(&chat_id) { "🔒 Заблокирована" } else { "🔓 Штатный режим" };
    let admin_status = match bot.get_chat_member(chat_id, bot.bot_id()).await {
        Ok(m) if matches!(m.status.as_str(), "administrator" | "creator") => "✅ Да (Админ)".into(),
        Ok(m) => format!("❌ Нет ({})", m.status),
        Err(e) => format!("❌ Ошибка ({e})"),
    };
    let text = format!(
        "⚙️ <b>Панель управления чатом</b>\n\n\
         ID Группы: <code>{chat_id}</code>\n\
         👁 Шпионаж сообщений: <b>{spy_status}</b>\n\
         🔒 Ограничение работы (/lockbot): <b>{lock_status}</b>\n\
         🤖 Права бота в группе: <b>{admin_status}</b>"
    );
    let kb = InlineKeyboardBuilder::new()
        .button("🔗 Экспортировать инвайт-ссылку", format!("db_gl_{chat_id}"))
        .button("👁 Режим Шпиона +/-", format!("db_gs_{chat_id}"))
        .button("🔒 Лок бота +/-", format!("db_glk_{chat_id}"))
        .button("📣 Написать сообщение (say)", format!("db_gsy_{chat_id}"))
        .button("⬅️ Назад к меню", format!("db_m_{chat_id}"))
        .adjust(1)
        .as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, text, kb).await;
}

async fn send_global_settings(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    edit_mid: Option<i64>,
) {
    let tax = state.tax_cache.get_global_tax(&state.db).await;
    let mut chances_txt = String::new();
    for &(gid, gtitle) in GAMES_CHANCE_LIST {
        let ch = state.chances.get_game_chance(&state.config, &state.db, &state.cache, gid).await;
        if gid == "crash" {
            let hint = if ch == -1 { "10%".into() } else { format!("{}%", 100 - ch) };
            chances_txt.push_str(&format!("  • {gtitle}: <b>{}</b> (Ист. краш: {hint})\n", fmt_chance(ch)));
        } else {
            chances_txt.push_str(&format!("  • {gtitle}: <b>{}</b>\n", fmt_chance(ch)));
        }
    }
    let maint = check_maintenance(&state.db, &state.cache).await;
    let maint_str = if maint { "🔴 ВКЛЮЧЕН (Тех. работы)" } else { "🟢 ВЫКЛЮЧЕН (Штатная работа)" };
    let text = format!(
        "🌍 <b>Глобальные настройки бота</b>\n\n\
         🛠 Режим тех. работ: <b>{maint_str}</b>\n\
         💸 Базовый налог на переводы: <b>{tax}%</b>\n\n\
         🎰 Установленные шансы побед:\n{chances_txt}"
    );
    let mut kb = InlineKeyboardBuilder::new()
        .button("🛠 Тех. работы +/-", format!("db_gtm_{chat_id}"))
        .button("📡 Рассылка (Broadcast)", format!("db_gbroadcast_prompt_{chat_id}"))
        .button("💸 Изменить налог", format!("db_gt_{chat_id}"))
        .button("🎰 Настройка шансов победы", format!("db_gch_{chat_id}"))
        .button("📝 Белый список групп", format!("db_gwl_{chat_id}"))
        .button("🏷 Управление промокодами", format!("db_promos_list_{chat_id}"))
        .button("🧹 Глобальный вайп экономики", format!("db_gwipes_{chat_id}"))
        .button("📦 Резервные копии (Бэкапы)", format!("db_backups_menu_{chat_id}"))
        .button("🪙 Управление криптой", format!("db_crypto_menu_{chat_id}"))
        .button("🤖 Дополнительные команды", format!("db_extra_cmds_{chat_id}"));
    if chat_id != 0 {
        kb = kb.button("⬅️ Назад к меню группы", format!("db_m_{chat_id}"));
    } else {
        kb = kb.button("⬅️ К выбору чатов", "db_sc_0");
    }
    let markup = kb.adjust_rows(&[2, 2, 2, 1, 1, 1, 1, 1]).as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, text, markup).await;
}

async fn send_game_chances_menu(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    edit_mid: Option<i64>,
) {
    let mut kb = InlineKeyboardBuilder::new();
    for &(gid, gtitle) in GAMES_CHANCE_LIST {
        let ch = state.chances.get_game_chance(&state.config, &state.db, &state.cache, gid).await;
        kb = kb.button(format!("{gtitle}: {}", fmt_chance(ch)), format!("db_gsc_{chat_id}_{gid}"));
    }
    let markup = kb.button("⬅️ Назад", format!("db_glob_{chat_id}")).adjust(1).as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, "🎰 <b>Настройка шансов выигрыша</b>\n\nВыберите игру для изменения шанса (0-100%, или -1 для честного рандома):".into(), markup).await;
}

async fn send_whitelist_view(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    edit_mid: Option<i64>,
) {
    let wl = state.get_whitelist(false).await;
    let mut text = String::from("📝 <b>Управление Белым Списком групп</b>\n\nСписок разрешённых чатов:");
    let mut kb = InlineKeyboardBuilder::new();
    if wl.is_empty() {
        text.push_str("\n<i>Список пуст.</i>");
    } else {
        for (cid, title) in wl {
            kb = kb.button(format!("❌ {} ({cid})", escape_html(&title)), format!("db_gwlr_{chat_id}_{cid}"));
        }
    }
    let markup = kb
        .button("➕ Разрешить чат (Добавить ID)", format!("db_gwla_{chat_id}"))
        .button("⬅️ Назад", format!("db_glob_{chat_id}"))
        .adjust(1).as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, text, markup).await;
}

async fn send_global_wipes_menu(bot: &BotClient, ui_cid: i64, chat_id: i64, edit_mid: Option<i64>) {
    let text = "🧹 <b>Меню Глобальных Сбросов (Вайп)</b>\n\n\
        1. <b>Сброс балансов</b> — деньги -> 500, вклады -> 0.\n\
        2. <b>Средний вайп</b> — деньги, инвентарь и биржа (сохраняются вклады/кланы).\n\
        3. <b>Полный вайп</b> — сбрасывается ВСЁ.\n\n⚠️ <b>ВСЕ ДЕЙСТВИЯ НЕОБРАТИМЫ!</b>";
    let markup = InlineKeyboardBuilder::new()
        .button("💸 Сбросить балансы (Soft)", format!("db_gwc_{chat_id}_balances"))
        .button("💣 Средний вайп (Mid-Wipe)", format!("db_gwc_{chat_id}_mid"))
        .button("☢️ ПОЛНЫЙ ВАЙП ЭКОНОМИКИ", format!("db_gwc_{chat_id}_economy"))
        .button("⬅️ Назад", format!("db_glob_{chat_id}"))
        .adjust(1).as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, text.into(), markup).await;
}

async fn send_promos_list(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    edit_mid: Option<i64>,
) {
    let docs = state.db.list_collection("bot_settings/promocodes/active").await.unwrap_or_default();
    let mut text = String::from("🏷 <b>Управление промокодами (Глобально)</b>\n\nАктивные промокоды:");
    let mut kb = InlineKeyboardBuilder::new();
    if docs.is_empty() {
        text.push_str("\n\n<i>Активных промокодов нет.</i>");
    } else {
        for (code, p_data) in docs {
            let reward = p_data.get("reward").and_then(|v| v.as_i64()).unwrap_or(0);
            let used = p_data.get("used_by").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
            let max_u = p_data.get("max_activations").and_then(|v| v.as_i64()).unwrap_or(0);
            kb = kb.button(format!("❌ {code} ({reward} сыр, {used}/{max_u} исп.)"), format!("db_promo_del_{chat_id}_{code}"));
        }
    }
    let markup = kb
        .button("➕ Создать промокод", format!("db_promo_create_{chat_id}"))
        .button("⬅️ Назад к глобальным", format!("db_glob_{chat_id}"))
        .adjust(1).as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, text, markup).await;
}

async fn send_backups_menu(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    edit_mid: Option<i64>,
) {
    let mut docs = state.db.list_collection("backups").await.unwrap_or_default();
    docs.sort_by_key(|(_, d)| -d.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(0));
    let mut kb = InlineKeyboardBuilder::new()
        .button("➕ Создать новый бэкап", format!("db_backup_create_{chat_id}"));
    for (bid, d) in docs.into_iter().take(15) {
        let dt = d.get("datetime").and_then(|v| v.as_str()).unwrap_or("Unknown");
        kb = kb.button(format!("📅 {bid} ({dt})"), format!("db_backup_view_{chat_id}_{bid}"));
    }
    let markup = kb.button("⬅️ Назад в глобальные", format!("db_glob_{chat_id}")).adjust(1).as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid,
        "📦 <b>Управление резервными копиями базы данных</b>\n\nВыберите копию для просмотра деталей и отката:".into(),
        markup
    ).await;
}

async fn send_crypto_menu(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    edit_mid: Option<i64>,
) {
    let coins = get_all_coins(state).await;
    let mut kb = InlineKeyboardBuilder::new()
        .button("➕ Создать новую монету (Листинг)", format!("db_crypto_add_{chat_id}"));
    for (cid, coin) in coins {
        let price = coin.get("prices").and_then(|v| v.as_array()).and_then(|a| a.last()).and_then(|v| v.as_i64()).unwrap_or(0);
        let name = coin.get("name").and_then(|v| v.as_str()).unwrap_or("Unknown");
        let tick = coin.get("ticker").and_then(|v| v.as_str()).unwrap_or(&cid);
        kb = kb.button(format!("🪙 {tick} ({name}) — {} сыр.", fmt_money(price)), format!("db_crypto_cview_{chat_id}_{cid}"));
    }
    let markup = kb.button("⬅️ Назад в глобальные", format!("db_glob_{chat_id}")).adjust(1).as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid,
        "🪙 <b>Управление криптовалютой на бирже</b>\n\nВыберите монету или создайте новую:".into(),
        markup
    ).await;
}

async fn send_crypto_coin_view(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    ticker: &str,
    edit_mid: Option<i64>,
) {
    let coins = get_all_coins(state).await;
    let Some(coin) = coins.get(ticker) else { return; };
    let prices_len = coin.get("prices").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
    let price = coin.get("prices").and_then(|v| v.as_array()).and_then(|a| a.last()).and_then(|v| v.as_i64()).unwrap_or(100);
    let name = coin.get("name").and_then(|v| v.as_str()).unwrap_or("Unknown");
    let tick = coin.get("ticker").and_then(|v| v.as_str()).unwrap_or(ticker);
    let cid = coin.get("creator").and_then(|v| v.as_i64()).unwrap_or(0);
    let markup = InlineKeyboardBuilder::new()
        .button("💸 Изменить курс (вручную)", format!("db_crypto_pr_{chat_id}_{ticker}"))
        .button("📈 Памп / 📉 Дамп (Краш)", format!("db_crypto_cr_{chat_id}_{ticker}"))
        .button("🗑 Делистинг (Удалить монету)", format!("db_crypto_del_{chat_id}_{ticker}"))
        .button("⬅️ Назад к списку", format!("db_crypto_menu_{chat_id}"))
        .adjust(1).as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, format!(
        "🪙 <b>Управление монетой {tick} ({name})</b>\n\n💰 Текущая цена: <b>{} сыр.</b>\n👤 ID создателя: <code>{cid}</code>\n📈 Длина истории цен: {prices_len} тиков",
        fmt_money(price)
    ), markup).await;
}

async fn send_extra_cmds_menu(bot: &BotClient, ui_cid: i64, chat_id: i64, edit_mid: Option<i64>) {
    let markup = InlineKeyboardBuilder::new()
        .button("🧹 Сбросить все кэши (Invalidate)", format!("db_ext_ccache_{chat_id}"))
        .button("💼 Управление банкирами", format!("db_ext_bankers_{chat_id}"))
        .button("🔒 Заблокировать/Разблокировать группу", format!("db_ext_lock_{chat_id}"))
        .button("📟 Системная консоль", format!("db_ext_eval_{chat_id}"))
        .button("⬅️ Назад в глобальные", format!("db_glob_{chat_id}"))
        .adjust(1).as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid,
        "🤖 <b>Панель дополнительных команд Создателя</b>\n\nИспользуйте быстрые ярлыки управления состоянием бота:".into(),
        markup
    ).await;
}

async fn send_clans_list(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    edit_mid: Option<i64>,
) {
    let docs = state.db.list_collection(&format!("chats/{chat_id}/clans")).await.unwrap_or_default();
    let mut text = String::from("🛡 <b>Управление кланами чата</b>\n\nВыберите клан:");
    let mut kb = InlineKeyboardBuilder::new();
    if docs.is_empty() {
        text.push_str("\n\n<i>В этой группе ещё не создано ни одного клана.</i>");
    } else {
        for (cname, c_data) in docs {
            let treasury = c_data.get("treasury").and_then(|v| v.as_i64()).unwrap_or(0);
            kb = kb.button(format!("🛡 {cname} ({} сыр)", fmt_money(treasury)), format!("db_clan_view_{chat_id}_{}", clan_hash(&cname)));
        }
    }
    let markup = kb.button("⬅️ Назад к меню", format!("db_m_{chat_id}")).adjust(1).as_markup();
    send_or_edit_screen(bot, ui_cid, edit_mid, text, markup).await;
}

async fn show_clan_detail(
    state: &AppState,
    bot: &BotClient,
    ui_cid: i64,
    chat_id: i64,
    clan_name: &str,
    edit_mid: Option<i64>,
) {
    let Some(c_data) = state.db.get_doc(&format!("chats/{chat_id}/clans/{clan_name}")).await.ok().flatten() else {
        let kb = InlineKeyboardBuilder::new().button("⬅️ Назад", format!("db_clans_list_{chat_id}")).as_markup();
        send_or_edit_screen(bot, ui_cid, edit_mid, "❌ Клан не найден или был распущен.".into(), kb).await;
        return;
    };
    let leader_id = c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let deputies: Vec<i64> = c_data.get("deputy_ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
    let members: Vec<i64> = c_data.get("members").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
    let treasury = c_data.get("treasury").and_then(|v| v.as_i64()).unwrap_or(0);
    let leader_name = state.user_mgr.get_user_data(chat_id, leader_id, None, None).await.ok()
        .and_then(|d| d.get("full_name").and_then(|v| v.as_str()).map(str::to_string))
        .unwrap_or_else(|| format!("ID: {leader_id}"));
    let mut member_lines = Vec::new();
    for m_id in &members {
        let m_name = state.user_mgr.get_user_data(chat_id, *m_id, None, None).await.ok()
            .and_then(|d| d.get("full_name").and_then(|v| v.as_str()).map(str::to_string))
            .unwrap_or_else(|| format!("ID: {m_id}"));
        let role = if *m_id == leader_id { "👑 Лидер" } else if deputies.contains(m_id) { "⭐ Зам" } else { "👤 Участник" };
        member_lines.push(format!("• <b>{}</b> ({role})", escape_html(&m_name)));
    }
    let ch = clan_hash(clan_name);
    let markup = InlineKeyboardBuilder::new()
        .button("💰 Установить казну", format!("db_clan_treasury_{chat_id}_{ch}"))
        .button("👑 Назначить Лидера", format!("db_clan_leader_{chat_id}_{ch}"))
        .button("👥 Управление составом", format!("db_clan_mlist_{chat_id}_{ch}"))
        .button("💥 Распустить клан", format!("db_clan_dask_{chat_id}_{ch}"))
        .button("⬅️ К списку кланов", format!("db_clans_list_{chat_id}"))
        .adjust(1).as_markup();
    let members_str = if member_lines.is_empty() { "<i>Нет участников</i>".into() } else { member_lines.join("\n") };
    send_or_edit_screen(bot, ui_cid, edit_mid, format!(
        "🛡 <b>Клан: {}</b>\n\n👑 Лидер: <b>{}</b> (<code>{leader_id}</code>)\n💰 Казна клана: <b>{}</b> сыр.\n\n👥 <b>Состав клана ({}):</b>\n{members_str}",
        escape_html(clan_name), escape_html(&leader_name), fmt_money(treasury), members.len()
    ), markup).await;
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

    // ─── GROUP SETTINGS ───
    if data.starts_with("db_g_") {
        if let Some(cid) = cb_i64(&parts, 2) { send_group_settings(state, bot, ui_cid, cid, Some(mid)).await; }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_gs_") {
        if let Some(cid) = cb_i64(&parts, 2) {
            let on = toggle_spy(state, cid).await;
            safe_answer(bot, cb, Some(if on { "Режим шпионажа включён." } else { "Режим шпионажа выключен." }), true).await;
            send_group_settings(state, bot, ui_cid, cid, Some(mid)).await;
        }
        return true;
    }
    if data.starts_with("db_glk_") {
        if let Some(cid) = cb_i64(&parts, 2) {
            let on = toggle_lock(state, cid).await;
            safe_answer(bot, cb, Some(if on { "Доступ бота заблокирован." } else { "Доступ бота разблокирован." }), true).await;
            send_group_settings(state, bot, ui_cid, cid, Some(mid)).await;
        }
        return true;
    }
    if data.starts_with("db_gl_") {
        if let Some(cid) = cb_i64(&parts, 2) {
            match bot.export_chat_invite_link(cid).await {
                Ok(link) => {
                    let _ = bot.send_html(ui_cid, format!("🔗 Ссылка на группу <code>{cid}</code>:\n{link}")).await;
                    safe_answer(bot, cb, Some("Ссылка экспортирована!"), false).await;
                }
                Err(e) => safe_answer(bot, cb, Some(&format!("❌ Ошибка: {e}")), true).await,
            }
        }
        return true;
    }
    if data.starts_with("db_gsy_") {
        if let Some(cid) = cb_i64(&parts, 2) {
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_say_text".into(), chat_id: cid, menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("🛑 Остановить трансляцию", format!("db_stop_say_{cid}")).as_markup();
            safe_edit(bot, ui_cid, mid, "📣 <b>Трансляция сообщений в группу</b>\n\nВсе ваши сообщения будут пересылаться в группу:".into(), Some(kb)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_stop_say_") {
        if let Some(cid) = cb_i64(&parts, 3) {
            clear_fsm(state, ui_cid, uid);
            safe_answer(bot, cb, Some("Трансляция остановлена"), false).await;
            send_group_settings(state, bot, ui_cid, cid, Some(mid)).await;
        }
        return true;
    }

    // ─── GLOBAL SETTINGS ───
    if data.starts_with("db_glob_") {
        let cid = cb_i64(&parts, 2).unwrap_or(0);
        clear_fsm(state, ui_cid, uid);
        send_global_settings(state, bot, ui_cid, cid, Some(mid)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_gtm_") {
        let cid = cb_i64(&parts, 2).unwrap_or(0);
        let new_val = !check_maintenance(&state.db, &state.cache).await;
        let _ = state.db.set_doc("bot_settings/maintenance", json!({ "active": new_val }), false).await;
        state.cache.set("maintenance_mode", json!(new_val), Some(60.0));
        safe_answer(bot, cb, Some(&format!("Режим тех. работ: {new_val}")), true).await;
        send_global_settings(state, bot, ui_cid, cid, Some(mid)).await;
        return true;
    }
    if data.starts_with("db_gbroadcast_prompt_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        set_fsm(state, ui_cid, uid, AdminFsmState {
            step: "waiting_for_global_broadcast".into(), chat_id: cid, menu_message_id: Some(mid), ..Default::default()
        });
        let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_glob_{cid}")).as_markup();
        safe_edit(bot, ui_cid, mid, "📡 <b>Создание глобальной рассылки</b>\n\nВведите сообщение для рассылки:".into(), Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_gt_") {
        let cid = cb_i64(&parts, 2).unwrap_or(0);
        set_fsm(state, ui_cid, uid, AdminFsmState {
            step: "waiting_for_global_tax".into(), chat_id: cid, menu_message_id: Some(mid), ..Default::default()
        });
        let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_glob_{cid}")).as_markup();
        safe_edit(bot, ui_cid, mid, "💸 <b>Изменение базовой ставки налога</b>\n\nВведите новый процент (0..100):".into(), Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_gch_") {
        let cid = cb_i64(&parts, 2).unwrap_or(0);
        send_game_chances_menu(state, bot, ui_cid, cid, Some(mid)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_gsc_") {
        let cid = cb_i64(&parts, 2).unwrap_or(0);
        let gname = parts.get(3).copied().unwrap_or("");
        set_fsm(state, ui_cid, uid, AdminFsmState {
            step: "waiting_for_chance_val".into(), chat_id: cid, game_name: Some(gname.into()),
            menu_message_id: Some(mid), ..Default::default()
        });
        let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_gch_{cid}")).as_markup();
        safe_edit(bot, ui_cid, mid, format!("🎰 <b>Шанс победы для {gname}</b>\n\nВведите целое число (0..100 или -1):"), Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_gwl_") {
        let cid = cb_i64(&parts, 2).unwrap_or(0);
        send_whitelist_view(state, bot, ui_cid, cid, Some(mid)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_gwlr_") {
        let cid = cb_i64(&parts, 2).unwrap_or(0);
        if let Some(rcid) = cb_i64(&parts, 3) {
            let ok = state.remove_from_whitelist(rcid).await;
            safe_answer(bot, cb, Some(if ok { "Группа удалена." } else { "Ошибка удаления." }), false).await;
            send_whitelist_view(state, bot, ui_cid, cid, Some(mid)).await;
        }
        return true;
    }
    if data.starts_with("db_gwla_") {
        let cid = cb_i64(&parts, 2).unwrap_or(0);
        set_fsm(state, ui_cid, uid, AdminFsmState {
            step: "waiting_for_whitelist_id".into(), chat_id: cid, menu_message_id: Some(mid), ..Default::default()
        });
        let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_gwl_{cid}")).as_markup();
        safe_edit(bot, ui_cid, mid, "📝 <b>Добавление группы в белый список</b>\n\nШаг 1: Введите числовой ID группы:".into(), Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_gwipes_") {
        let cid = cb_i64(&parts, 2).unwrap_or(0);
        send_global_wipes_menu(bot, ui_cid, cid, Some(mid)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_gwc_") {
        let cid = cb_i64(&parts, 2).unwrap_or(0);
        let wtype = parts.get(3).copied().unwrap_or("");
        if parts.get(4) != Some(&"confirmed") {
            let tname = match wtype {
                "balances" => "Сброс балансов (Soft-Wipe)",
                "mid" => "Средний вайп экономики",
                _ => "ГЛОБАЛЬНЫЙ ВАЙП ЭКОНОМИКИ",
            };
            let kb = InlineKeyboardBuilder::new()
                .button("💥 ПОДТВЕРДИТЬ СБРОС", format!("db_gwc_{cid}_{wtype}_confirmed"))
                .button("❌ Отмена", format!("db_gwipes_{cid}"))
                .adjust(1).as_markup();
            arm_confirmation(state, ui_cid, uid, &kb);
            safe_edit(bot, ui_cid, mid, format!("🚨 <b>ТРЕБУЕТСЯ ПОДТВЕРЖДЕНИЕ!</b> 🚨\n\nДействие: <b>{tname}</b>\nУверены?"), Some(kb)).await;
            safe_answer(bot, cb, None, false).await;
            return true;
        }
        if !consume_confirmation(state, ui_cid, uid, data) {
            safe_answer(bot, cb, Some("Подтверждение устарело."), true).await;
            return true;
        }
        if !check_maintenance(&state.db, &state.cache).await {
            safe_answer(bot, cb, Some("Сначала включите техрежим."), true).await;
            return true;
        }
        if backup_database(state).await.is_err() {
            safe_answer(bot, cb, Some("Сброс отменён: резервная копия не создана."), true).await;
            return true;
        }
        state.user_mgr.clear_user_cache_safely().await;
        let wl = state.get_whitelist(false).await;
        let mut uwiped = 0_i64;
        let mut cwiped = 0_i64;
        if wtype == "mid" || wtype == "economy" {
            let (p1, p2) = { let mut r = rand::thread_rng(); (r.gen_range(100..=500), r.gen_range(100..=500)) };
            let _ = state.db.set_doc("bot_settings/crypto_coins", json!({
                "coins": {
                    "chsyr": {"name": "Китайская Сыроежка", "ticker": "CH_SYR", "prices": [p1], "creator": 0},
                    "espsyr": {"name": "Испанская Сыроежка", "ticker": "ESP_SYR", "prices": [p2], "creator": 0}
                },
                "last_update": now_secs() as i64
            }), false).await;
        }
        for wcid in wl.keys() {
            for (duid, u_data) in state.db.list_collection(&format!("chats/{wcid}/users")).await.unwrap_or_default() {
                let mut m = Map::new();
                m.insert("balance".into(), json!(500));
                if wtype == "balances" {
                    m.insert("bank_deposit".into(), json!(0));
                } else {
                    let empty_inv = Map::new();
                    let inv_ref = u_data.get("inventory").and_then(|v| v.as_object()).unwrap_or(&empty_inv);
                    m.insert("inventory".into(), Value::Object(preserve_protected_inventory(inv_ref, false)));
                    if wtype == "mid" {
                        m.insert("is_vip".into(), json!(false));
                    } else {
                        m.insert("bank_deposit".into(), json!(0));
                        m.insert("debts".into(), json!({}));
                        m.insert("skills".into(), json!({}));
                        m.insert("pet".into(), Value::Null);
                    }
                }
                if state.db.set_doc(&format!("chats/{wcid}/users/{duid}"), Value::Object(m), true).await.is_ok() {
                    uwiped += 1;
                }
            }
            if wtype == "economy" {
                for (clid, _) in state.db.list_collection(&format!("chats/{wcid}/clans")).await.unwrap_or_default() {
                    let mut cm = Map::new();
                    cm.insert("treasury".into(), json!(0));
                    if state.db.update_doc(&format!("chats/{wcid}/clans/{clid}"), cm).await.is_ok() {
                        cwiped += 1;
                    }
                }
            }
        }
        state.user_mgr.discard_user_cache().await;
        if wtype == "economy" {
            state.bank_cache.clear();
        }
        safe_answer(bot, cb, Some(&format!("Экономика сброшена! ({uwiped} иг., {cwiped} кл.)")), true).await;
        send_global_wipes_menu(bot, ui_cid, cid, Some(mid)).await;
        return true;
    }

    // ─── PROMOS ───
    if data.starts_with("db_promos_list_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        send_promos_list(state, bot, ui_cid, cid, Some(mid)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_promo_del_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        let code = parts[4..].join("_");
        let _ = state.db.delete_doc(&format!("bot_settings/promocodes/active/{code}")).await;
        safe_answer(bot, cb, Some(&format!("Промокод {code} удалён!")), true).await;
        send_promos_list(state, bot, ui_cid, cid, Some(mid)).await;
        return true;
    }
    if data.starts_with("db_promo_create_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        set_fsm(state, ui_cid, uid, AdminFsmState {
            step: "waiting_for_promo_code".into(), chat_id: cid, menu_message_id: Some(mid), ..Default::default()
        });
        let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_promos_list_{cid}")).as_markup();
        safe_edit(bot, ui_cid, mid, "🏷 <b>Создание промокода</b>\n\nШаг 1: Введите код промокода:".into(), Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }

    // ─── BACKUPS ───
    if data.starts_with("db_backups_menu_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        send_backups_menu(state, bot, ui_cid, cid, Some(mid)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_backup_create_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        match backup_database(state).await {
            Ok(_) => safe_answer(bot, cb, Some("✅ Бэкап успешно создан!"), true).await,
            Err(e) => safe_answer(bot, cb, Some(&format!("❌ Ошибка: {e}")), true).await,
        }
        send_backups_menu(state, bot, ui_cid, cid, Some(mid)).await;
        return true;
    }
    if data.starts_with("db_backup_view_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        let bid = parts[4..].join("_");
        let Some(d) = state.db.get_doc(&format!("backups/{bid}")).await.ok().flatten() else {
            safe_answer(bot, cb, Some("❌ Бэкап не найден."), true).await;
            return true;
        };
        let dt = d.get("datetime").and_then(|v| v.as_str()).unwrap_or("Unknown");
        let ts = d.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(0);
        let info_str = if let Some(pl) = d.get("payload").and_then(|v| v.as_str()) {
            match decode_backup(pl) {
                Ok(bdata) => {
                    let chats = bdata.get("chats").and_then(|v| v.as_object());
                    let n_c = chats.map(|m| m.len()).unwrap_or(0);
                    let n_u: usize = chats.map(|m| m.values().filter_map(|c| c.get("users").and_then(|v| v.as_object()).map(|o| o.len())).sum()).unwrap_or(0);
                    let n_b: usize = chats.map(|m| m.values().filter_map(|c| c.get("banks").and_then(|v| v.as_object()).map(|o| o.len())).sum()).unwrap_or(0);
                    let n_k: usize = chats.map(|m| m.values().filter_map(|c| c.get("clans").and_then(|v| v.as_object()).map(|o| o.len())).sum()).unwrap_or(0);
                    format!("🏢 Чатов: {n_c}\n👤 Игроков: {n_u}\n🏦 Банков: {n_b}\n🛡 Кланов: {n_k}")
                }
                Err(_) => "⚠️ Копия повреждена.".into(),
            }
        } else { "❌ Нет данных".into() };
        let kb = InlineKeyboardBuilder::new()
            .button("🔄 Восстановить базу из бэкапа", format!("db_backup_rest_conf_{cid}_{bid}"))
            .button("⬅️ К списку бэкапов", format!("db_backups_menu_{cid}"))
            .adjust(1).as_markup();
        safe_edit(bot, ui_cid, mid, format!(
            "📄 <b>Информация о бэкапе:</b> <code>{bid}</code>\n\n📅 Дата создания: <b>{dt} UTC</b>\n🔑 Timestamp: <code>{ts}</code>\n\n📊 <b>Содержимое бэкапа:</b>\n{info_str}\n\n⚠️ Требуется техрежим."
        ), Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_backup_rest_conf_") {
        let cid = cb_i64(&parts, 4).unwrap_or(0);
        let bid = parts[5..].join("_");
        let kb = InlineKeyboardBuilder::new()
            .button("🔥 Да, начать восстановление", format!("db_backup_rest_exec_{cid}_{bid}"))
            .button("❌ Отмена", format!("db_backup_view_{cid}_{bid}"))
            .adjust(1).as_markup();
        arm_confirmation(state, ui_cid, uid, &kb);
        safe_edit(bot, ui_cid, mid, format!("⚠️⚠️⚠️ <b>ВНИМАНИЕ! ПОЛНЫЙ ОТКАТ БАЗЫ ДАННЫХ</b> ⚠️⚠️⚠️\n\nВосстановить из <code>{bid}</code>?"), Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_backup_rest_exec_") {
        if !consume_confirmation(state, ui_cid, uid, data) {
            safe_answer(bot, cb, Some("Подтверждение устарело."), true).await;
            return true;
        }
        let cid = cb_i64(&parts, 4).unwrap_or(0);
        let bid = parts[5..].join("_");
        let txt = match restore_database(state, &bid).await {
            Ok(_) => {
                safe_answer(bot, cb, Some("✅ Успешно восстановлено!"), true).await;
                format!("✅ База данных успешно восстановлена из <code>{bid}</code>!")
            }
            Err(e) => {
                safe_answer(bot, cb, Some(&format!("❌ Ошибка: {e}")), true).await;
                format!("❌ Ошибка восстановления: <code>{}</code>", escape_html(&e))
            }
        };
        let kb = InlineKeyboardBuilder::new().button("⬅️ Назад", format!("db_backup_view_{cid}_{bid}")).as_markup();
        safe_edit(bot, ui_cid, mid, txt, Some(kb)).await;
        return true;
    }

    // ─── CRYPTO ───
    if data.starts_with("db_crypto_menu_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        send_crypto_menu(state, bot, ui_cid, cid, Some(mid)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_crypto_add_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        set_fsm(state, ui_cid, uid, AdminFsmState {
            step: "waiting_for_coin_ticker".into(), chat_id: cid, menu_message_id: Some(mid), ..Default::default()
        });
        let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_crypto_menu_{cid}")).as_markup();
        safe_edit(bot, ui_cid, mid, "🪙 <b>Листинг новой монеты</b>\n\nШаг 1: Введите тикер (лат. буквы/цифры, до 8 симв.):".into(), Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_crypto_cview_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        let ticker = parts[4..].join("_").to_lowercase();
        send_crypto_coin_view(state, bot, ui_cid, cid, &ticker, Some(mid)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_crypto_pr_") || data.starts_with("db_crypto_cr_") {
        let is_price = data.starts_with("db_crypto_pr_");
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        let ticker = parts[4..].join("_").to_lowercase();
        set_fsm(state, ui_cid, uid, AdminFsmState {
            step: if is_price { "waiting_for_coin_price" } else { "waiting_for_coin_crash" }.into(),
            chat_id: cid, coin_ticker: Some(ticker.clone()), menu_message_id: Some(mid), ..Default::default()
        });
        let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_crypto_cview_{cid}_{ticker}")).as_markup();
        let prompt = if is_price {
            format!("💸 <b>Изменение курса {}</b>\n\nВведите новый курс (> 0):", ticker.to_uppercase())
        } else {
            format!("📈📉 <b>Памп / Дамп {}</b>\n\nВведите процент от -99 до +1000:", ticker.to_uppercase())
        };
        safe_edit(bot, ui_cid, mid, prompt, Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_crypto_del_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        let ticker = parts[4..].join("_").to_lowercase();
        let kb = InlineKeyboardBuilder::new()
            .button("🔥 Да, удалить и вернуть средства", format!("db_crypto_dexec_{cid}_{ticker}"))
            .button("❌ Отмена", format!("db_crypto_cview_{cid}_{ticker}"))
            .adjust(1).as_markup();
        arm_confirmation(state, ui_cid, uid, &kb);
        safe_edit(bot, ui_cid, mid, format!("⚠️ <b>ДЕЛИСТИНГ МОНЕТЫ {}</b>\n\nУдалить монету и вернуть средства держателям?", ticker.to_uppercase()), Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_crypto_dexec_") {
        if !consume_confirmation(state, ui_cid, uid, data) {
            safe_answer(bot, cb, Some("Подтверждение устарело."), true).await;
            return true;
        }
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        let ticker = parts[4..].join("_").to_lowercase();
        let removed_coin = {
            let _cg = state.crypto_lock.lock().await;
            let mut coins = get_all_coins_locked(state).await;
            let c = coins.remove(&ticker);
            if c.is_some() {
                save_coins_locked(state, &coins).await;
            }
            c
        };
        if let Some(coin) = removed_coin {
            let last_price = coin.get("prices").and_then(|v| v.as_array()).and_then(|a| a.last()).and_then(|v| v.as_f64()).unwrap_or(100.0) as i64;
            let mut refunded_cnt = 0_i64;
            let mut total_refund = 0_i64;
            for (c_id_str, _) in state.db.list_collection("chats").await.unwrap_or_default() {
                for (u_id_str, ud) in state.db.list_collection(&format!("chats/{c_id_str}/users")).await.unwrap_or_default() {
                    let qty = ud.get("crypto_portfolio").and_then(|v| v.get(&ticker)).and_then(|v| v.as_i64()).unwrap_or(0);
                    if qty > 0 {
                        if let (Ok(c_i), Ok(u_i)) = (c_id_str.parse::<i64>(), u_id_str.parse::<i64>()) {
                            let eff_cid = state.user_mgr.resolve_chat_id(c_i, u_i);
                            let lock = state.user_mgr.get_user_lock(eff_cid, u_i);
                            let _ug = lock.lock().await;
                            if let Ok(mut u_doc) = state.user_mgr.get_user_data_locked(eff_cid, u_i, None, None).await {
                                let mut port = u_doc.get("crypto_portfolio").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                                let q = port.remove(&ticker).and_then(|v| v.as_i64()).unwrap_or(0);
                                if q > 0 {
                                    let refund = q.saturating_mul(last_price);
                                    let bal = u_doc.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
                                    u_doc["balance"] = json!(bal.saturating_add(refund));
                                    u_doc["crypto_portfolio"] = Value::Object(port);
                                    state.user_mgr.set_in_cache(eff_cid, u_i, u_doc).await;
                                    state.user_mgr.mark_dirty(eff_cid, u_i);
                                    refunded_cnt += 1;
                                    total_refund = total_refund.saturating_add(refund);
                                }
                            }
                            drop(_ug);
                            let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, u_i).await;
                        }
                    }
                }
            }
            safe_answer(bot, cb, Some("✅ Делистинг выполнен!"), true).await;
            let kb = InlineKeyboardBuilder::new().button("⬅️ В крипто-меню", format!("db_crypto_menu_{cid}")).as_markup();
            safe_edit(bot, ui_cid, mid, format!(
                "🗑 Монета <b>{}</b> удалена с биржи.\n💰 Возвращено {refunded_cnt} игрокам: <b>{} сыр.</b>",
                escape_html(&ticker.to_uppercase()), fmt_money(total_refund)
            ), Some(kb)).await;
        }
        return true;
    }

    // ─── EXTRA CMDS ───
    if data.starts_with("db_extra_cmds_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        send_extra_cmds_menu(bot, ui_cid, cid, Some(mid)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_ext_ccache_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        state.user_mgr.clear_user_cache_safely().await;
        state.bank_cache.clear();
        state.cache.clear();
        safe_answer(bot, cb, Some("✅ Все локальные кэши успешно сброшены!"), true).await;
        send_extra_cmds_menu(bot, ui_cid, cid, Some(mid)).await;
        return true;
    }
    if data.starts_with("db_ext_bankers_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        let wl = state.get_whitelist(false).await;
        let mut text = String::from("💼 <b>Список официальных Банкиров во всех чатах:</b>\n\n");
        let mut kb = InlineKeyboardBuilder::new();
        let mut found = false;
        for (c_id_str, _) in state.db.list_collection("chats").await.unwrap_or_default() {
            let title = c_id_str.parse::<i64>().ok().and_then(|c| wl.get(&c)).cloned().unwrap_or_else(|| format!("Чат {c_id_str}"));
            for (u_id_str, ud) in state.db.list_collection(&format!("chats/{c_id_str}/users")).await.unwrap_or_default() {
                if ud.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) {
                    let uname = escape_html(ud.get("username").and_then(|v| v.as_str()).unwrap_or("NoUsername"));
                    let title_esc = escape_html(&title);
                    let bal = ud.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
                    text.push_str(&format!("• 🏢 {title_esc}: @{uname} (<code>{u_id_str}</code>) — {} сыр.\n", fmt_money(bal)));
                    kb = kb.button(format!("❌ Разжаловать @{uname} ({title})"), format!("db_ext_delbanker_{cid}_{c_id_str}_{u_id_str}"));
                    found = true;
                }
            }
        }
        if !found { text.push_str("<i>Банкиры не найдены.</i>"); }
        let markup = kb.button("⬅️ Назад", format!("db_extra_cmds_{cid}")).adjust(1).as_markup();
        safe_edit(bot, ui_cid, mid, text, Some(markup)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_ext_delbanker_") {
        if let (Some(cid), Some(tcid), Some(tuid)) = (cb_i64(&parts, 3), cb_i64(&parts, 4), cb_i64(&parts, 5)) {
            let _ = state.user_mgr.update_user_field(tcid, tuid, "is_banker", json!(false)).await;
            state.user_mgr.invalidate_user_cache(tcid, tuid).await;
            safe_answer(bot, cb, Some("✅ Банкир успешно разжалован!"), true).await;
            let _ = Box::pin(try_handle_callback(state, bot, cb, msg, &format!("db_ext_bankers_{cid}"))).await;
        }
        return true;
    }
    if data.starts_with("db_ext_lock_") {
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        let locked = get_locked_chats(state).await;
        let mut text = String::from("🔒 <b>Управление блокировками бота в группах</b>\n\n");
        if locked.is_empty() {
            text.push_str("Заблокированных групп нет.");
        } else {
            for lid in locked { text.push_str(&format!("  • <code>{lid}</code>\n")); }
        }
        text.push_str("\nВведите ID группы (например -100...) для переключения:");
        set_fsm(state, ui_cid, uid, AdminFsmState {
            step: "waiting_for_lock_chat_id".into(), chat_id: cid, menu_message_id: Some(mid), ..Default::default()
        });
        let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_extra_cmds_{cid}")).as_markup();
        safe_edit(bot, ui_cid, mid, text, Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_ext_eval_") {
        if !state.config.enable_admin_eval {
            safe_answer(bot, cb, Some("Выполнение кода отключено на сервере."), true).await;
            return true;
        }
        let cid = cb_i64(&parts, 3).unwrap_or(0);
        set_fsm(state, ui_cid, uid, AdminFsmState {
            step: "waiting_for_eval_code".into(), chat_id: cid, menu_message_id: Some(mid), ..Default::default()
        });
        let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_extra_cmds_{cid}")).as_markup();
        safe_edit(bot, ui_cid, mid, "📟 <b>Системная диагностика</b>\n\nВведите команду (<code>stats</code>, <code>workers</code>, <code>dirty</code>):".into(), Some(kb)).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }

    // ─── CLANS ───
    if data.starts_with("db_clans_list_") {
        if let Some(cid) = cb_i64(&parts, 3) {
            clear_fsm(state, ui_cid, uid);
            send_clans_list(state, bot, ui_cid, cid, Some(mid)).await;
        }
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_clan_") {
        let Some((cid, cname, member_opt)) = parse_clan_cb(state, data).await else {
            safe_answer(bot, cb, Some("❌ Клан не найден."), true).await;
            return true;
        };
        if data.starts_with("db_clan_view_") {
            show_clan_detail(state, bot, ui_cid, cid, &cname, Some(mid)).await;
            safe_answer(bot, cb, None, false).await;
        } else if data.starts_with("db_clan_treasury_") {
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_clan_treasury".into(), chat_id: cid, clan_name: Some(cname.clone()),
                menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_clan_view_{cid}_{}", clan_hash(&cname))).as_markup();
            safe_edit(bot, ui_cid, mid, format!("💰 <b>Изменение казны клана: {}</b>\n\nВведите новую сумму:", escape_html(&cname)), Some(kb)).await;
            safe_answer(bot, cb, None, false).await;
        } else if data.starts_with("db_clan_leader_") {
            set_fsm(state, ui_cid, uid, AdminFsmState {
                step: "waiting_for_clan_leader".into(), chat_id: cid, clan_name: Some(cname.clone()),
                menu_message_id: Some(mid), ..Default::default()
            });
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_clan_view_{cid}_{}", clan_hash(&cname))).as_markup();
            safe_edit(bot, ui_cid, mid, format!("👑 <b>Смена лидера клана: {}</b>\n\nВведите @username или ID нового Лидера:", escape_html(&cname)), Some(kb)).await;
            safe_answer(bot, cb, None, false).await;
        } else if data.starts_with("db_clan_dask_") || data.starts_with("db_clan_del_ask_") {
            let ch = clan_hash(&cname);
            let kb = InlineKeyboardBuilder::new()
                .button("💥 Да, распустить клан", format!("db_clan_dconf_{cid}_{ch}"))
                .button("❌ Отмена", format!("db_clan_view_{cid}_{ch}"))
                .adjust(1).as_markup();
            arm_confirmation(state, ui_cid, uid, &kb);
            safe_edit(bot, ui_cid, mid, format!("🚨 <b>ТРЕБУЕТСЯ ПОДТВЕРЖДЕНИЕ!</b> 🚨\n\nРаспустить клан <b>{}</b>?", escape_html(&cname)), Some(kb)).await;
            safe_answer(bot, cb, None, false).await;
        } else if data.starts_with("db_clan_dconf_") || data.starts_with("db_clan_del_confirm_") {
            if !consume_confirmation(state, ui_cid, uid, data) {
                safe_answer(bot, cb, Some("Подтверждение устарело."), true).await;
                return true;
            }
            if let Some(cd) = state.db.get_doc(&format!("chats/{cid}/clans/{cname}")).await.ok().flatten() {
                if let Some(members) = cd.get("members").and_then(|v| v.as_array()) {
                    for m in members {
                        if let Some(m_id) = m.as_i64() {
                            let _ = state.user_mgr.update_user_field(cid, m_id, "clan", Value::Null).await;
                            let _ = state.user_mgr.flush_user_cache_immediately(cid, m_id).await;
                        }
                    }
                }
                let _ = state.db.delete_doc(&format!("chats/{cid}/clans/{cname}")).await;
                safe_answer(bot, cb, Some(&format!("Клан {cname} распущен!")), true).await;
            }
            send_clans_list(state, bot, ui_cid, cid, Some(mid)).await;
        } else if data.starts_with("db_clan_mlist_") || data.starts_with("db_clan_members_list_") {
            if let Some(cd) = state.db.get_doc(&format!("chats/{cid}/clans/{cname}")).await.ok().flatten() {
                let lid = cd.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
                let deps: Vec<i64> = cd.get("deputy_ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
                let mems: Vec<i64> = cd.get("members").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
                let ch = clan_hash(&cname);
                let mut kb = InlineKeyboardBuilder::new();
                for m_id in mems {
                    let m_name = state.user_mgr.get_user_data(cid, m_id, None, None).await.ok().and_then(|d| d.get("full_name").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_else(|| format!("ID: {m_id}"));
                    let role = if m_id == lid { "👑" } else if deps.contains(&m_id) { "⭐" } else { "👤" };
                    kb = kb.button(format!("{role} {m_name}"), format!("db_clan_mem_{cid}_{m_id}_{ch}"));
                }
                let markup = kb.button("⬅️ Назад к деталям клана", format!("db_clan_view_{cid}_{ch}")).adjust(1).as_markup();
                safe_edit(bot, ui_cid, mid, format!("👥 <b>Состав клана {}</b>\n\nВыберите участника:", escape_html(&cname)), Some(markup)).await;
            }
            safe_answer(bot, cb, None, false).await;
        } else if let Some(member_id) = member_opt {
            if let Some(cd) = state.db.get_doc(&format!("chats/{cid}/clans/{cname}")).await.ok().flatten() {
                let lid = cd.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
                let mut deps: Vec<i64> = cd.get("deputy_ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
                let mut mems: Vec<i64> = cd.get("members").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
                let ch = clan_hash(&cname);
                if data.starts_with("db_clan_prom_") || data.starts_with("db_clan_promote_") {
                    if !deps.contains(&member_id) {
                        deps.push(member_id);
                        let mut m = Map::new(); m.insert("deputy_ids".into(), json!(deps));
                        let _ = state.db.update_doc(&format!("chats/{cid}/clans/{cname}"), m).await;
                    }
                    safe_answer(bot, cb, Some("Участник назначен Заместителем!"), true).await;
                } else if data.starts_with("db_clan_dem_") || data.starts_with("db_clan_demote_") {
                    deps.retain(|&x| x != member_id);
                    let mut m = Map::new(); m.insert("deputy_ids".into(), json!(deps));
                    let _ = state.db.update_doc(&format!("chats/{cid}/clans/{cname}"), m).await;
                    safe_answer(bot, cb, Some("Заместитель разжалован!"), true).await;
                } else if data.starts_with("db_clan_kck_") || data.starts_with("db_clan_kick_") {
                    if member_id == lid {
                        safe_answer(bot, cb, Some("❌ Нельзя исключить лидера клана!"), true).await;
                        return true;
                    }
                    mems.retain(|&x| x != member_id);
                    deps.retain(|&x| x != member_id);
                    let mut m = Map::new(); m.insert("members".into(), json!(mems)); m.insert("deputy_ids".into(), json!(deps));
                    let _ = state.db.update_doc(&format!("chats/{cid}/clans/{cname}"), m).await;
                    let _ = state.user_mgr.update_user_field(cid, member_id, "clan", Value::Null).await;
                    safe_answer(bot, cb, Some("Игрок исключён из клана!"), true).await;
                    let _ = Box::pin(try_handle_callback(state, bot, cb, msg, &format!("db_clan_mlist_{cid}_{ch}"))).await;
                    return true;
                } else if data.starts_with("db_clan_ltr_") || data.starts_with("db_clan_leadtransfer_") {
                    deps.retain(|&x| x != member_id);
                    let mut m = Map::new(); m.insert("leader_id".into(), json!(member_id)); m.insert("deputy_ids".into(), json!(deps));
                    let _ = state.db.update_doc(&format!("chats/{cid}/clans/{cname}"), m).await;
                    let _ = state.user_mgr.update_user_field(cid, member_id, "clan", json!(cname)).await;
                    safe_answer(bot, cb, Some("Лидерство передано!"), true).await;
                } else {
                    safe_answer(bot, cb, None, false).await;
                }
                // Render member view
                let cd2 = state.db.get_doc(&format!("chats/{cid}/clans/{cname}")).await.ok().flatten().unwrap_or(cd);
                let lid2 = cd2.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
                let deps2: Vec<i64> = cd2.get("deputy_ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
                let m_name = state.user_mgr.get_user_data(cid, member_id, None, None).await.ok().and_then(|d| d.get("full_name").and_then(|v| v.as_str()).map(str::to_string)).unwrap_or_else(|| format!("ID: {member_id}"));
                let role_desc = if member_id == lid2 { "👑 Лидер" } else if deps2.contains(&member_id) { "⭐ Заместитель" } else { "👤 Участник" };
                let mut kb = InlineKeyboardBuilder::new();
                if member_id != lid2 {
                    if deps2.contains(&member_id) {
                        kb = kb.button("👤 Сделать Участником", format!("db_clan_dem_{cid}_{member_id}_{ch}"));
                    } else {
                        kb = kb.button("⭐ Сделать Заместителем", format!("db_clan_prom_{cid}_{member_id}_{ch}"));
                    }
                    kb = kb
                        .button("👑 Сделать Лидером", format!("db_clan_ltr_{cid}_{member_id}_{ch}"))
                        .button("👞 Исключить из клана", format!("db_clan_kck_{cid}_{member_id}_{ch}"));
                }
                let markup = kb.button("⬅️ К списку участников", format!("db_clan_mlist_{cid}_{ch}")).adjust(1).as_markup();
                safe_edit(bot, ui_cid, mid, format!(
                    "👤 <b>Управление участником</b>\n\nКлан: <b>{}</b>\nИгрок: <b>{}</b> (ID: <code>{member_id}</code>)\nРоль: <b>{role_desc}</b>",
                    escape_html(&cname), escape_html(&m_name)
                ), Some(markup)).await;
            }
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
        "waiting_for_say_text" => {
            if let Err(e) = bot.copy_message(cid, ui_cid, message.message_id).await {
                if let Err(e2) = bot.send_html(cid, escape_html(txt)).await {
                    let _ = bot.send_html(ui_cid, format!("❌ Ошибка отправки: {e} / {e2}")).await;
                }
            }
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_global_tax" => {
            let Some(tax) = parse_int(txt, false, Some(0), Some(100)) else {
                let _ = bot.send_html(ui_cid, "❌ Налог должен быть целым от 0 до 100:").await;
                return true;
            };
            state.tax_cache.set_global_tax(Arc::clone(&state.db), tax).await;
            let wl = state.get_whitelist(false).await;
            let ann = if tax >= 15 {
                format!("🏛 <b>Указ Казначейства:</b> Налоговая ставка изменена. Теперь налог составляет <b>{tax}%</b>.")
            } else {
                format!("📢 <b>Экономические реформы:</b> Базовый налог на переводы установлен на уровне <b>{tax}%</b>.")
            };
            let mut notified = 0usize;
            for wcid in wl.keys() {
                if bot.send_html(*wcid, ann.clone()).await.is_ok() { notified += 1; }
            }
            let _ = bot.send_html(ui_cid, format!("✅ Базовый налог установлен на {tax}%. Уведомлено {notified} чатов.")).await;
            clear_fsm(state, ui_cid, uid);
            if cid != 0 { show_group_main_screen(state, bot, ui_cid, cid, mid, false).await; } else { show_chat_select_screen(state, bot, ui_cid, mid, 0).await; }
            true
        }
        "waiting_for_chance_val" => {
            let Some(gname) = &fsm.game_name else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(val) = parse_int(txt, true, Some(-1), Some(100)) else {
                let _ = bot.send_html(ui_cid, "❌ Процент должен быть числом от -1 до 100:").await;
                return true;
            };
            state.chances.set_game_chance(Arc::clone(&state.db), gname, val).await;
            let msg_txt = if val == -1 {
                format!("✅ В игре <b>{gname}</b> включён честный рандом.")
            } else {
                format!("✅ Для игры <b>{gname}</b> установлен шанс победы: {val}%")
            };
            let _ = bot.send_html(ui_cid, msg_txt).await;
            clear_fsm(state, ui_cid, uid);
            send_game_chances_menu(state, bot, ui_cid, cid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_whitelist_id" => {
            let Some(target_cid) = parse_int(txt, true, None, None) else {
                let _ = bot.send_html(ui_cid, "❌ ID чата должен быть целым числом:").await;
                return true;
            };
            let mut next = fsm.clone();
            next.step = "waiting_for_whitelist_title".into();
            next.target_chat_id = Some(target_cid);
            set_fsm(state, ui_cid, uid, next);
            let kb = InlineKeyboardBuilder::new().button("❌ Отмена", format!("db_gwl_{cid}")).as_markup();
            let _ = bot.send_message(kazik_tg::SendMessageParams::new(ui_cid, format!("📝 <b>Добавление группы {target_cid}</b>\n\nШаг 2: Введите название для этой группы:")).markup(Some(kb))).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_whitelist_title" => {
            let Some(tcid) = fsm.target_chat_id else { clear_fsm(state, ui_cid, uid); return true; };
            state.add_to_whitelist(tcid, txt).await;
            let _ = bot.send_html(ui_cid, format!("✅ Группа <b>{}</b> ({tcid}) добавлена в белый список.", escape_html(txt))).await;
            clear_fsm(state, ui_cid, uid);
            send_whitelist_view(state, bot, ui_cid, cid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_global_broadcast" => {
            let wl = state.get_whitelist(false).await;
            let _ = bot.send_html(ui_cid, format!("📡 <b>Рассылка запущена!</b>\nЧатов: {}\n\nБот оповестит о завершении.", wl.len())).await;
            let st = Arc::clone(state);
            let from_cid = ui_cid;
            let from_mid = message.message_id;
            let text_fallback = txt.to_string();
            let creator_uid = uid;
            tokio::spawn(async move {
                let mut ok = 0usize;
                let mut fail = 0usize;
                for wcid in wl.keys() {
                    let res = if st.bot.copy_message(*wcid, from_cid, from_mid).await.is_ok() {
                        true
                    } else if !text_fallback.is_empty() {
                        st.bot.send_html(*wcid, text_fallback.clone()).await.is_ok()
                    } else { false };
                    if res { ok += 1; } else { fail += 1; }
                    tokio::time::sleep(Duration::from_millis(150)).await;
                }
                let _ = st.bot.send_html(creator_uid, format!("✅ <b>Рассылка завершена!</b>\n\nУспешно: <b>{ok}</b>\nНе удалось: <b>{fail}</b>")).await;
            });
            clear_fsm(state, ui_cid, uid);
            send_global_settings(state, bot, ui_cid, cid, mid).await;
            true
        }
        "waiting_for_clan_treasury" => {
            let Some(cname) = &fsm.clan_name else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(val) = parse_int(txt, false, Some(0), None) else {
                let _ = bot.send_html(ui_cid, "❌ Сумма — положительное целое число:").await;
                return true;
            };
            let mut m = Map::new(); m.insert("treasury".into(), json!(val));
            let _ = state.db.update_doc(&format!("chats/{cid}/clans/{cname}"), m).await;
            let _ = bot.send_html(ui_cid, format!("✅ Казна клана <b>{}</b> изменена на {} сыроежек.", escape_html(cname), fmt_money(val))).await;
            let cname_c = cname.clone();
            clear_fsm(state, ui_cid, uid);
            show_clan_detail(state, bot, ui_cid, cid, &cname_c, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_clan_leader" => {
            let Some(cname) = &fsm.clan_name else { clear_fsm(state, ui_cid, uid); return true; };
            let Some((tid, td)) = state.user_mgr.get_user_by_username_or_id(cid, txt).await else {
                let _ = bot.send_html(ui_cid, "❌ Пользователь не найден в базе чата:").await;
                return true;
            };
            if let Some(cd) = state.db.get_doc(&format!("chats/{cid}/clans/{cname}")).await.ok().flatten() {
                let mut mems: Vec<i64> = cd.get("members").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
                if !mems.contains(&tid) { mems.push(tid); }
                let mut deps: Vec<i64> = cd.get("deputy_ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_i64()).collect()).unwrap_or_default();
                deps.retain(|&x| x != tid);
                let mut m = Map::new();
                m.insert("leader_id".into(), json!(tid));
                m.insert("members".into(), json!(mems));
                m.insert("deputy_ids".into(), json!(deps));
                let _ = state.db.update_doc(&format!("chats/{cid}/clans/{cname}"), m).await;
                let _ = state.user_mgr.update_user_field(cid, tid, "clan", json!(cname)).await;
                let _ = state.user_mgr.flush_user_cache_immediately(cid, tid).await;
            }
            let _ = bot.send_html(ui_cid, format!("✅ Лидером клана <b>{}</b> назначен {} ({tid}).", escape_html(cname), escape_html(td.get("full_name").and_then(|v| v.as_str()).unwrap_or("Игрок")))).await;
            let cname_c = cname.clone();
            clear_fsm(state, ui_cid, uid);
            show_clan_detail(state, bot, ui_cid, cid, &cname_c, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_promo_code" => {
            let code = txt.to_uppercase();
            if code.is_empty() || code.len() > 24 || !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                let _ = bot.send_html(ui_cid, "Код: 1–24 латинских буквы, цифры, дефис или подчёркивание.").await;
                return true;
            }
            if state.db.get_doc(&format!("bot_settings/promocodes/active/{code}")).await.ok().flatten().is_some() {
                let _ = bot.send_html(ui_cid, "❌ Такой промокод уже существует. Введите другое имя:").await;
                return true;
            }
            let mut next = fsm.clone();
            next.step = "waiting_for_promo_reward".into();
            next.promo_code = Some(code.clone());
            set_fsm(state, ui_cid, uid, next);
            let _ = bot.send_html(ui_cid, format!("🏷 <b>Промокод {code}</b>\n\nШаг 2: Введите сумму награды в сыроежках:")).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_promo_reward" => {
            let Some(code) = &fsm.promo_code else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(reward) = parse_int(txt, false, Some(1), None) else {
                let _ = bot.send_html(ui_cid, "❌ Награда — целое число больше нуля:").await;
                return true;
            };
            let mut next = fsm.clone();
            next.step = "waiting_for_promo_max_uses".into();
            next.promo_reward = reward;
            set_fsm(state, ui_cid, uid, next);
            let _ = bot.send_html(ui_cid, format!("🏷 <b>Промокод {code} (Награда: {reward} сыр)</b>\n\nШаг 3: Введите максимальное количество использований:")).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_promo_max_uses" => {
            let Some(code) = &fsm.promo_code else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(max_u) = parse_int(txt, false, Some(1), None) else {
                let _ = bot.send_html(ui_cid, "❌ Количество активаций — целое больше нуля:").await;
                return true;
            };
            let _ = state.db.set_doc(&format!("bot_settings/promocodes/active/{code}"), json!({
                "reward": fsm.promo_reward, "max_activations": max_u, "used_by": []
            }), false).await;
            let _ = bot.send_html(ui_cid, format!("✅ Промокод <b>{code}</b> создан!\nНаграда: {} сыроежек\nЛимит: {max_u}", fsm.promo_reward)).await;
            clear_fsm(state, ui_cid, uid);
            send_promos_list(state, bot, ui_cid, cid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_coin_ticker" => {
            let ticker: String = txt.to_lowercase().chars().take(8).collect();
            if ticker.is_empty() || !ticker.chars().all(|c| c.is_ascii_alphanumeric()) {
                let _ = bot.send_html(ui_cid, "❌ Тикер должен содержать только буквы и цифры:").await;
                return true;
            }
            if get_all_coins(state).await.contains_key(&ticker) {
                let _ = bot.send_html(ui_cid, "❌ Такой тикер уже занят. Введите другой:").await;
                return true;
            }
            let mut next = fsm.clone();
            next.step = "waiting_for_coin_name".into();
            next.coin_ticker = Some(ticker.clone());
            set_fsm(state, ui_cid, uid, next);
            let _ = bot.send_html(ui_cid, format!("🪙 <b>Монета {}</b>\n\nШаг 2: Введите полное название монеты:", ticker.to_uppercase())).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_coin_name" => {
            let Some(ticker) = fsm.coin_ticker.clone() else { clear_fsm(state, ui_cid, uid); return true; };
            let name = escape_html(&txt.chars().take(32).collect::<String>());
            let start_p = { rand::thread_rng().gen_range(100..=500) };
            {
                let _cg = state.crypto_lock.lock().await;
                let mut coins = get_all_coins_locked(state).await;
                coins.insert(ticker.clone(), json!({
                    "name": name, "ticker": ticker.to_uppercase(), "prices": [start_p], "creator": uid
                }));
                save_coins_locked(state, &coins).await;
            }
            let _ = bot.send_html(ui_cid, format!("✅ Монета <b>{name}</b> ({}) добавлена на биржу!\n💰 Начальный курс: {} сыр.", escape_html(&ticker.to_uppercase()), fmt_money(start_p))).await;
            clear_fsm(state, ui_cid, uid);
            send_crypto_menu(state, bot, ui_cid, cid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_coin_price" => {
            let Some(ticker) = fsm.coin_ticker.clone() else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(price) = parse_int(txt, false, Some(1), None) else {
                let _ = bot.send_html(ui_cid, "❌ Курс монеты должен быть целым числом больше нуля:").await;
                return true;
            };
            let found = {
                let _cg = state.crypto_lock.lock().await;
                let mut coins = get_all_coins_locked(state).await;
                if let Some(coin) = coins.get_mut(&ticker).and_then(|v| v.as_object_mut()) {
                    let mut prices = coin.get("prices").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                    prices.push(json!(price));
                    coin.insert("prices".into(), Value::Array(prices));
                    save_coins_locked(state, &coins).await;
                    true
                } else {
                    false
                }
            };
            if found {
                let _ = bot.send_html(ui_cid, format!("✅ Курс монеты <b>{}</b> изменен на <b>{} сыр.</b>", escape_html(&ticker.to_uppercase()), fmt_money(price))).await;
            }
            clear_fsm(state, ui_cid, uid);
            send_crypto_coin_view(state, bot, ui_cid, cid, &ticker, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_coin_crash" => {
            let Some(ticker) = fsm.coin_ticker.clone() else { clear_fsm(state, ui_cid, uid); return true; };
            let Some(pct) = parse_int(txt, true, Some(-99), Some(1000)) else {
                let _ = bot.send_html(ui_cid, "❌ Процент должен быть целым числом от -99 до +1000:").await;
                return true;
            };
            let updated_p = {
                let _cg = state.crypto_lock.lock().await;
                let mut coins = get_all_coins_locked(state).await;
                if let Some(coin) = coins.get_mut(&ticker).and_then(|v| v.as_object_mut()) {
                    let mut prices = coin.get("prices").and_then(|v| v.as_array()).cloned().unwrap_or_else(|| vec![json!(100)]);
                    let last_p = prices.last().and_then(|v| v.as_f64()).unwrap_or(100.0);
                    let new_p = ((last_p * (1.0 + pct as f64 / 100.0)) as i64).max(1);
                    prices.push(json!(new_p));
                    coin.insert("prices".into(), Value::Array(prices));
                    save_coins_locked(state, &coins).await;
                    Some(new_p)
                } else {
                    None
                }
            };
            if let Some(new_p) = updated_p {
                let sign = if pct >= 0 { "+" } else { "" };
                let _ = bot.send_html(ui_cid, format!("📊 Курс монеты <b>{}</b> изменен на <b>{sign}{pct}%</b>! Текущая цена: <b>{} сыр.</b>", escape_html(&ticker.to_uppercase()), fmt_money(new_p))).await;
            }
            clear_fsm(state, ui_cid, uid);
            send_crypto_coin_view(state, bot, ui_cid, cid, &ticker, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_lock_chat_id" => {
            let Some(tcid) = parse_int(txt, true, None, None) else {
                let _ = bot.send_html(ui_cid, "❌ ID группы должен быть целым числом:").await;
                return true;
            };
            let on = toggle_lock(state, tcid).await;
            let st_word = if on { "заблокирован" } else { "разблокирован" };
            let _ = bot.send_html(ui_cid, format!("✅ Чат <code>{tcid}</code> успешно {st_word}!")).await;
            clear_fsm(state, ui_cid, uid);
            send_extra_cmds_menu(bot, ui_cid, cid, mid).await;
            let _ = bot.delete_message(ui_cid, message.message_id).await;
            true
        }
        "waiting_for_eval_code" => {
            clear_fsm(state, ui_cid, uid);
            let out = match txt.to_lowercase().as_str() {
                "stats" => format!("dirty={}, wl={}, locked={}", state.user_mgr.dirty_len(), state.get_whitelist(false).await.len(), get_locked_chats(state).await.len()),
                "workers" => serde_json::to_string_pretty(&state.runtime_status.payload().await).unwrap_or_default(),
                "dirty" => format!("dirty_profiles={}", state.user_mgr.dirty_len()),
                _ => "Rust runtime: доступные диагностические команды — stats, workers, dirty".into(),
            };
            let _ = bot.send_html(ui_cid, format!("📟 <b>Результат:</b>\n<pre>{}</pre>", escape_html(&out))).await;
            send_extra_cmds_menu(bot, ui_cid, cid, mid).await;
            true
        }
        _ => false,
    }
}
