pub mod banks_players;
pub mod global_clans;

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, InlineKeyboardMarkup,
    Message, SendMessageParams,
};

use crate::escape::escape_html;
use crate::state::{AdminFsmState, AppState};
use crate::utils::format_spaces;

pub const GAMES_CHANCE_LIST: &[(&str, &str)] = &[
    ("slots", "🎰 Slots (Слоты)"),
    ("cups", "🥤 Cups (Стаканчики)"),
    ("roulette", "🎡 Roulette (Рулетка)"),
    ("blackjack", "🃏 Blackjack (Блэкджек)"),
    ("baccarat", "🃏 Baccarat (Баккара)"),
    ("craps", "🎲 Craps (Кости)"),
    ("poker", "🃏 Poker (Видеопокер)"),
    ("crash", "🚀 Crash (Авиатор)"),
];

pub const CONFIRMATION_TTL_SECS: f64 = 120.0;

pub fn is_creator(state: &AppState, user_id: i64) -> bool {
    state.config.creator_ids.contains(&user_id)
}

pub fn fmt_money(n: i64) -> String {
    format_spaces(n)
}

pub fn fmt_chance(ch: i64) -> String {
    if ch == -1 {
        "Честный рандом".to_string()
    } else {
        format!("{ch}%")
    }
}

pub fn parse_int(raw: &str, allow_negative: bool, min: Option<i64>, max: Option<i64>) -> Option<i64> {
    let cleaned = raw
        .replace(' ', "")
        .replace(',', "")
        .replace('\u{00a0}', "");
    let val = cleaned.trim().parse::<i64>().ok()?;
    if !allow_negative && val < 0 {
        return None;
    }
    if min.is_some_and(|lo| val < lo) || max.is_some_and(|hi| val > hi) {
        return None;
    }
    Some(val)
}

pub fn parse_float(raw: &str, min: Option<f64>, max: Option<f64>) -> Option<f64> {
    let cleaned = raw.replace(',', ".").replace(' ', "");
    let val = cleaned.trim().parse::<f64>().ok()?;
    if !val.is_finite() {
        return None;
    }
    if min.is_some_and(|lo| val < lo) || max.is_some_and(|hi| val > hi) {
        return None;
    }
    Some(val)
}

pub fn split_cb(data: &str) -> Vec<&str> {
    data.split('_').collect()
}

pub fn cb_i64(parts: &[&str], idx: usize) -> Option<i64> {
    parts.get(idx).and_then(|s| s.parse::<i64>().ok())
}

pub async fn safe_answer(bot: &BotClient, cb: &CallbackQuery, text: Option<&str>, alert: bool) {
    let _ = bot.answer_callback_query(&cb.id, text, alert).await;
}

pub async fn safe_edit(
    bot: &BotClient,
    chat_id: i64,
    msg_id: i64,
    text: String,
    markup: Option<InlineKeyboardMarkup>,
) {
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg_id, text).markup(markup))
        .await;
}

pub async fn edit_or_send_menu(
    state: &AppState,
    bot: &BotClient,
    chat_id: i64,
    user_id: i64,
    menu_msg_id: Option<i64>,
    text: String,
    markup: InlineKeyboardMarkup,
) {
    if let Some(mid) = menu_msg_id {
        if bot
            .edit_message_text(
                EditMessageTextParams::new(chat_id, mid, text.clone()).markup(Some(markup.clone())),
            )
            .await
            .is_ok()
        {
            return;
        }
    }
    if let Ok(sent) = bot
        .send_message(SendMessageParams::new(chat_id, text).markup(Some(markup)))
        .await
    {
        if let Some(mut entry) = state.admin_fsm.get_mut(&(chat_id, user_id)) {
            entry.menu_message_id = Some(sent.message_id);
        }
    }
}

pub fn set_fsm(state: &AppState, chat_id: i64, user_id: i64, fsm: AdminFsmState) {
    state.admin_fsm.insert((chat_id, user_id), fsm);
}

pub fn clear_fsm(state: &AppState, chat_id: i64, user_id: i64) {
    state.admin_fsm.remove(&(chat_id, user_id));
}

pub fn arm_confirmation(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    markup: &InlineKeyboardMarkup,
) {
    let mut actions = HashSet::new();
    for row in &markup.inline_keyboard {
        for btn in row {
            if let Some(cb_d) = &btn.callback_data {
                if cb_d != "db_noop" && cb_d != "noop" && cb_d != "db_close" {
                    actions.insert(cb_d.clone());
                }
            }
        }
    }
    let joined = actions.into_iter().collect::<Vec<_>>().join("|");
    state
        .admin_confirmations
        .insert((chat_id, user_id), (joined, now_secs() + CONFIRMATION_TTL_SECS));
}

pub fn consume_confirmation(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    callback_data: &str,
) -> bool {
    let Some((_, (allowed, exp))) = state.admin_confirmations.remove(&(chat_id, user_id)) else {
        return false;
    };
    now_secs() <= exp && allowed.split('|').any(|a| a == callback_data)
}

pub async fn send_or_edit_screen(
    bot: &BotClient,
    chat_id: i64,
    msg_id: Option<i64>,
    text: String,
    markup: InlineKeyboardMarkup,
) -> Option<i64> {
    if let Some(mid) = msg_id {
        if bot
            .edit_message_text(
                EditMessageTextParams::new(chat_id, mid, text.clone()).markup(Some(markup.clone())),
            )
            .await
            .is_ok()
        {
            return Some(mid);
        }
    }
    bot.send_message(SendMessageParams::new(chat_id, text).markup(Some(markup)))
        .await
        .ok()
        .map(|m| m.message_id)
}

pub async fn cmd_cancel(state: &AppState, bot: &BotClient, message: &Message) -> bool {
    let Some(user) = &message.from else { return false };
    if !is_creator(state, user.id) {
        return false;
    }
    let Some((_, fsm)) = state.admin_fsm.remove(&(message.chat.id, user.id)) else {
        return false;
    };
    if let Some(mid) = fsm.menu_message_id {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                message.chat.id,
                mid,
                "❌ Действие отменено Создателем.",
            ))
            .await;
    }
    let _ = bot.send_html(message.chat.id, "❌ Ввод отменён.").await;
    let _ = bot.delete_message(message.chat.id, message.message_id).await;
    true
}

pub async fn cmd_admin_main(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        return;
    }
    clear_fsm(state, message.chat.id, user.id);
    if message.chat.is_private() {
        show_chat_select_screen(state, bot, message.chat.id, None, 0).await;
    } else {
        show_group_main_screen(state, bot, message.chat.id, message.chat.id, None, false).await;
    }
}

pub async fn show_chat_select_screen(
    state: &AppState,
    bot: &BotClient,
    ui_chat_id: i64,
    edit_msg_id: Option<i64>,
    page: usize,
) {
    let wl = state.get_whitelist(false).await;
    let priority_cid: i64 = -1004314722890;
    let mut items: Vec<(i64, String)> = Vec::new();
    if let Some(t) = wl.get(&priority_cid) {
        items.push((priority_cid, t.clone()));
    }
    for (&cid, t) in &wl {
        if cid != priority_cid {
            items.push((cid, t.clone()));
        }
    }

    let page_size = 8;
    let total_pages = (items.len().max(1) + page_size - 1) / page_size;
    let page = page.min(total_pages.saturating_sub(1));
    let start = page * page_size;
    let end = (start + page_size).min(items.len());

    let mut kb = InlineKeyboardBuilder::new();
    let mut rows = Vec::new();
    for (cid, title) in &items[start..end] {
        kb = kb.button(format!("🏢 {title}"), format!("db_m_{cid}"));
        rows.push(1usize);
    }
    if total_pages > 1 {
        let prev = page.saturating_sub(1);
        let next = (page + 1).min(total_pages - 1);
        kb = kb
            .button(if page > 0 { "⬅️" } else { "⏹" }, format!("db_sc_{prev}"))
            .button(format!("{}/{total_pages}", page + 1), "db_noop")
            .button(
                if page + 1 < total_pages { "➡️" } else { "⏹" },
                format!("db_sc_{next}"),
            );
        rows.push(3);
    }
    kb = kb
        .button("🌍 Глобальные настройки бота", "db_glob_0")
        .button("❌ Закрыть", "db_close");
    rows.push(1);
    rows.push(1);

    let text = "🛠 <b>Панель Создателя: Выберите чат для управления</b>".to_string();
    send_or_edit_screen(
        bot,
        ui_chat_id,
        edit_msg_id,
        text,
        kb.adjust_rows(&rows).as_markup(),
    )
    .await;
}

pub async fn show_group_main_screen(
    _state: &AppState,
    bot: &BotClient,
    ui_chat_id: i64,
    target_chat_id: i64,
    edit_msg_id: Option<i64>,
    is_edit: bool,
) {
    let chat_title = bot
        .get_chat(target_chat_id)
        .await
        .ok()
        .and_then(|c| c.title)
        .unwrap_or_else(|| "Группа".to_string());
    let text = format!(
        "🛠 <b>Панель Создателя</b>\n\
         🏢 Чат: <b>{}</b> (<code>{target_chat_id}</code>)\n\n\
         Выберите категорию настроек:",
        escape_html(&chat_title)
    );
    let mut kb = InlineKeyboardBuilder::new()
        .button("🏦 Управление банками", format!("db_b_{target_chat_id}"))
        .button("👤 Управление игроками", format!("db_p_{target_chat_id}"))
        .button("🛡 Управление кланами", format!("db_clans_list_{target_chat_id}"))
        .button("⚙️ Настройки группы", format!("db_g_{target_chat_id}"))
        .button("🌍 Глобальные настройки", format!("db_glob_{target_chat_id}"));
    if ui_chat_id > 0 {
        kb = kb.button("⬅️ Сменить чат", "db_sc_0");
    }
    let markup = kb.button("❌ Закрыть", "db_close").adjust(1).as_markup();

    if is_edit {
        if let Some(mid) = edit_msg_id {
            safe_edit(bot, ui_chat_id, mid, text, Some(markup)).await;
            return;
        }
    }
    let _ = bot
        .send_message(SendMessageParams::new(ui_chat_id, text).markup(Some(markup)))
        .await;
}

pub async fn cmd_broadcast(
    state: &Arc<AppState>,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        return;
    }
    let txt = raw_args.trim();
    if txt.is_empty() {
        set_fsm(
            state,
            message.chat.id,
            user.id,
            AdminFsmState {
                step: "waiting_for_global_broadcast".into(),
                chat_id: message.chat.id,
                ..Default::default()
            },
        );
        let _ = bot
            .send_html(
                message.chat.id,
                "📡 <b>Глобальная рассылка</b>\n\nОтправьте сообщение (текст, фото или пересылку), которое нужно разослать во все чаты:",
            )
            .await;
        return;
    }

    let wl = state.get_whitelist(false).await;
    let _ = bot
        .send_html(
            message.chat.id,
            format!("📡 <b>Рассылка запущена!</b>\nЧатов: {}\n\nБот оповестит о завершении.", wl.len()),
        )
        .await;
    let st = Arc::clone(state);
    let creator_id = user.id;
    let body = txt.to_string();
    tokio::spawn(async move {
        let mut success = 0usize;
        let mut fail = 0usize;
        for cid in wl.keys() {
            if st.bot.send_html(*cid, body.clone()).await.is_ok() {
                success += 1;
            } else {
                fail += 1;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        let _ = st
            .bot
            .send_html(
                creator_id,
                format!("✅ <b>Рассылка завершена!</b>\n\nУспешно: <b>{success}</b>\nНе удалось: <b>{fail}</b>"),
            )
            .await;
    });
}

pub async fn handle_admin_callback(state: &Arc<AppState>, bot: &BotClient, cb: &CallbackQuery) -> bool {
    let data = cb.data.as_deref().unwrap_or("");
    if data == "db_noop" || data == "noop" {
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if !data.starts_with("db_") {
        return false;
    }
    if !is_creator(state, cb.from.id) {
        safe_answer(bot, cb, Some("❌ Доступ только для Создателя."), true).await;
        return true;
    }
    let Some(msg) = &cb.message else { return true };

    if data == "db_close" {
        clear_fsm(state, msg.chat.id, cb.from.id);
        let _ = bot.delete_message(msg.chat.id, msg.message_id).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_sc_") {
        let parts = split_cb(data);
        let page = parts.get(2).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        show_chat_select_screen(state, bot, msg.chat.id, Some(msg.message_id), page).await;
        safe_answer(bot, cb, None, false).await;
        return true;
    }
    if data.starts_with("db_m_") {
        if let Some(cid) = cb_i64(&split_cb(data), 2) {
            clear_fsm(state, msg.chat.id, cb.from.id);
            show_group_main_screen(state, bot, msg.chat.id, cid, Some(msg.message_id), true).await;
            safe_answer(bot, cb, None, false).await;
        } else {
            safe_answer(bot, cb, Some("❌ Ошибка данных."), true).await;
        }
        return true;
    }

    if banks_players::try_handle_callback(state, bot, cb, msg, data).await {
        return true;
    }
    if global_clans::try_handle_callback(state, bot, cb, msg, data).await {
        return true;
    }

    safe_answer(bot, cb, None, false).await;
    true
}

pub async fn handle_admin_fsm_message(
    state: &Arc<AppState>,
    bot: &BotClient,
    message: &Message,
) -> bool {
    let Some(user) = &message.from else { return false };
    if !is_creator(state, user.id) {
        return false;
    }
    let Some(fsm) = state.admin_fsm.get(&(message.chat.id, user.id)).map(|v| v.clone()) else {
        return false;
    };

    if banks_players::try_handle_fsm(state, bot, message, &fsm).await {
        return true;
    }
    if global_clans::try_handle_fsm(state, bot, message, &fsm).await {
        return true;
    }
    false
}

pub fn execution_asset_path(state: &AppState) -> std::path::PathBuf {
    Path::new(&state.config.assets_root).join("execution.png")
}

pub fn make_execution_caption(target_id: i64, target_name: &str) -> String {
    format!(
        "⚖️ <b>ВЫСШАЯ МЕРА НАКАЗАНИЯ!</b>\n\n\
         Пользователь <b>{}</b> (<code>{target_id}</code>) признан виновным \
         в предательстве и приговорён к <b>казни</b>!\n\n\
         ⚔️ <i>Приговор приведён в исполнение по воле Создателя.</i>\n\
         💀 Да смилуются боги над его душой!",
        escape_html(target_name)
    )
}
