use std::time::Duration;

use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder,
    InlineKeyboardMarkup, Message, SendMessageParams,
};
use regex::Regex;
use std::sync::OnceLock;

use crate::casino_utils::ask_casino_confirmation;
use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::game_ai::{get_ai_stats, play_round, reset_ai_memory, AiGameStats};
use crate::state::{AppState, RpsGame};
use crate::utils::format_spaces;

pub const MIN_BET: i64 = 100;
pub const MAX_BET: i64 = 1_000_000_000;
pub const CREDIT_LIMIT: i64 = -5_000;
const VIP_PROFIT_BONUS_PCT: f64 = 0.10;
const AI_THINK_DELAY_MS: u64 = 650;
const GAME_TTL_SECS: f64 = 3600.0;
const SEPARATOR: &str = "━━━━━━━━━━━━━━━━━━━━";

fn move_emoji(m: &str) -> &'static str {
    match m {
        "r" => "🪨",
        "s" => "✂️",
        "p" => "🧻",
        _ => "❓",
    }
}

fn move_name(m: &str) -> &'static str {
    match m {
        "r" => "Камень",
        "s" => "Ножницы",
        "p" => "Бумага",
        _ => "?",
    }
}

fn move_label(m: &str) -> String {
    format!("{} {}", move_emoji(m), move_name(m))
}

fn translate_profile(prof: &str) -> String {
    match prof {
        "unknown" => "Неопределённый (мало игр)".to_string(),
        "random" => "🎲 Непредсказуемый (Случайный)".to_string(),
        "sticky" => "📌 Прилипчивый (повторяет ходы)".to_string(),
        "biased" => "⚖️ Предвзятый (есть любимый ход)".to_string(),
        "predictable" => "📉 Предсказуемый (шаблонный)".to_string(),
        "balanced" => "⚖️ Сбалансированный".to_string(),
        other => other.to_string(),
    }
}

fn streak_line(streak: i64) -> String {
    if streak > 0 {
        format!("🔥 Серия побед ИИ: <b>{streak}</b>")
    } else if streak < 0 {
        format!("👑 Ваша серия побед: <b>{}</b>", -streak)
    } else {
        String::new()
    }
}

fn bet_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d+(?:[.,]\d+)?)(кк|kk|к|k|м|m)?$").unwrap())
}

pub fn parse_bet(args: &str) -> Result<i64, String> {
    let raw = args
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_lowercase()
        .replace('_', "");
    if raw.is_empty() {
        return Err(
            "Укажите ставку: <code>/rps 100</code> (можно <code>5к</code>, <code>2кк</code>)"
                .to_string(),
        );
    }
    let Some(caps) = bet_regex().captures(&raw) else {
        return Err("Ставка должна быть числом. Пример: <code>/rps 100</code>".to_string());
    };
    let num_str = caps.get(1).unwrap().as_str().replace(',', ".");
    let num_val: f64 = num_str
        .parse()
        .map_err(|_| "Ставка должна быть числом. Пример: <code>/rps 100</code>".to_string())?;
    let mult = match caps.get(2).map(|m| m.as_str()) {
        Some("к") | Some("k") => 1_000.0,
        Some("кк") | Some("kk") | Some("м") | Some("m") => 1_000_000.0,
        _ => 1.0,
    };
    let value = (num_val * mult) as i64;
    if value < MIN_BET {
        return Err(format!(
            "Минимальная ставка — {} сыроежек.",
            format_spaces(MIN_BET)
        ));
    }
    if value > MAX_BET {
        return Err(format!(
            "Максимальная ставка — {} сыроежек.",
            format_spaces(MAX_BET)
        ));
    }
    Ok(value)
}

fn rps_keyboard(bet: i64, uid: i64) -> InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button(move_label("r"), format!("rpsP:{bet}:{uid}:r"))
        .button(move_label("s"), format!("rpsP:{bet}:{uid}:s"))
        .button(move_label("p"), format!("rpsP:{bet}:{uid}:p"))
        .button("❌ Отмена", format!("cas_cancel_{uid}"))
        .adjust(3)
        .as_markup()
}

fn post_game_keyboard(bet: i64, uid: i64) -> InlineKeyboardMarkup {
    let mut b = InlineKeyboardBuilder::new().button("🔁 Ещё раз", format!("rpsA:{bet}:{uid}"));
    if bet.saturating_mul(2) <= MAX_BET {
        b = b.button("2️⃣ Удвоить", format!("rpsA:{}:{uid}", bet * 2));
    }
    b.button("📊 Статистика ИИ", format!("rpsS:{uid}"))
        .button("❌ Выйти", format!("cas_cancel_{uid}"))
        .adjust(2)
        .as_markup()
}

fn intro_text(full_name: &str, bet: i64) -> String {
    format!(
        "🪨✂️🧻 <b>Камень-Ножницы-Бумага против ИИ</b>\n\n\
         Игрок: <b>{full_name}</b>\n\
         Ставка: <b>{}</b> сыроежек\n\n\
         <i>Сделайте ваш выбор! ИИ уже сделал свой скрытый прогноз.</i>",
        format_spaces(bet)
    )
}

fn render_stats(full_name: &str, stats: &AiGameStats) -> String {
    let profile_desc = translate_profile(&stats.profile);
    let wr_pct = (stats.winrate_ai * 100.0).round() as i64;
    let st_line = streak_line(stats.streak);
    let st_disp = if st_line.is_empty() {
        "Серия: <b>0</b>".to_string()
    } else {
        st_line
    };
    format!(
        "🧠 <b>ИИ-Анализ: {full_name}</b>\n\n\
         • Профиль стиля: <b>{profile_desc}</b>\n\
         • Ходов проанализировано: <b>{}</b>\n\
         • Точность ИИ: <b>{wr_pct}%</b>\n\
         • Побед ИИ: <b>{}</b> | Ваших побед: <b>{}</b> | Ничьих: <b>{}</b>\n\
         • {st_disp}\n\
         • Память модели: <b>{} байт</b>, узлов: <b>{}</b>",
        stats.total_moves,
        stats.ai_wins,
        stats.player_wins,
        stats.draws,
        stats.slot_size_bytes,
        stats.transition_keys,
    )
}

async fn check_block_reason(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    data: &serde_json::Value,
) -> Option<&'static str> {
    if data
        .get("is_banned")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Some("🚫 Вы забанены и не можете играть.");
    }
    let active =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(data))
            .await;
    if active.iter().any(|d| d == "gonorrhea") {
        return Some("🦠 <b>Гонорея</b>: Крупье брезгует играть с вами. Лечитесь!");
    }
    if active.iter().any(|d| d == "rabies") {
        return Some("🦠 <b>Бешенство</b>: Вы пугаете других игроков. Лечитесь!");
    }
    None
}

fn purge_stale_games(state: &AppState) {
    let now = now_secs();
    state
        .active_rps_games
        .retain(|_, g| now - g.ts <= GAME_TTL_SECS);
}

pub async fn cmd_rps(state: &AppState, bot: &BotClient, message: &Message, args: &str) {
    let Some(user) = &message.from else { return };
    let bet = match parse_bet(args) {
        Ok(b) => b,
        Err(e) => {
            let _ = bot.send_html(message.chat.id, e).await;
            return;
        }
    };

    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), user.username.as_deref())
        .await
    else {
        return;
    };

    if let Some(reason) = check_block_reason(state, chat_id, user_id, &data).await {
        let _ = bot.send_html(chat_id, reason).await;
        return;
    }

    let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if bal - bet < CREDIT_LIMIT {
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "💸 Ваш кредитный лимит ({}) исчерпан. Пополните баланс.",
                    format_spaces(CREDIT_LIMIT)
                ),
            )
            .await;
        return;
    }

    ask_casino_confirmation(bot, message, "rps", bet, None).await;
}

pub async fn cb_rps_confirm(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⌛ Сообщение устарело."), true)
            .await;
        return;
    };
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split('_').collect();
    let Ok(bet) = parts.get(3).and_then(|s| s.parse::<i64>().ok()).ok_or(()) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ошибка обработки ставки."), false)
            .await;
        return;
    };
    if let Some(owner_id) = parts.get(4).and_then(|s| s.parse::<i64>().ok()) {
        if cb.from.id != owner_id {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⛔ Это не ваша ставка!"), true)
                .await;
            return;
        }
    }
    if !(MIN_BET..=MAX_BET).contains(&bet) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Некорректная ставка."), true)
            .await;
        return;
    }

    let chat_id = msg.chat.id;
    let msg_id = msg.message_id;
    let user_id = cb.from.id;

    if !state.confirm_locks.try_acquire(chat_id, msg_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ваша ставка уже обрабатывается..."), true)
            .await;
        return;
    }

    let full_name = escape_html(&cb.from.full_name());
    if let Ok(udata) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    {
        if udata
            .get("is_banned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            state.confirm_locks.release(chat_id, msg_id);
            let _ = bot
                .answer_callback_query(&cb.id, Some("Вы забанены."), true)
                .await;
            return;
        }
    }

    let res = state
        .user_mgr
        .update_user_balance(chat_id, user_id, -bet, Some(CREDIT_LIMIT))
        .await;
    if !matches!(res, Ok(Some(_))) {
        state.confirm_locks.release(chat_id, msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств!"), true)
            .await;
        return;
    }

    let _ = bot.delete_message(chat_id, msg_id).await;
    if let Ok(sent) = bot
        .send_message(
            SendMessageParams::new(chat_id, intro_text(&full_name, bet))
                .markup(Some(rps_keyboard(bet, user_id))),
        )
        .await
    {
        purge_stale_games(state);
        state.active_rps_games.insert(
            (chat_id, sent.message_id),
            RpsGame {
                uid: user_id,
                bet,
                ts: now_secs(),
            },
        );
    } else {
        let _ = state.user_mgr.update_user_balance(chat_id, user_id, bet, None).await;
    }
    state.confirm_locks.release(chat_id, msg_id);
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cb_rps_again(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split(':').collect();
    if parts.len() < 3 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let Ok(bet) = parts[1].parse::<i64>() else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    let Ok(uid) = parts[2].parse::<i64>() else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };

    if cb.from.id != uid {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Это не ваша игра!"), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⌛ Сообщение устарело."), true)
            .await;
        return;
    };
    if !(MIN_BET..=MAX_BET).contains(&bet) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Некорректная ставка."), true)
            .await;
        return;
    }

    let chat_id = msg.chat.id;
    let key = (chat_id, msg.message_id);
    if !state.pending_rps_bets.insert(key) || state.active_rps_games.contains_key(&key) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ставка уже обрабатывается..."), true)
            .await;
        return;
    }

    let full_name = escape_html(&cb.from.full_name());
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, uid, Some(&full_name), cb.from.username.as_deref())
        .await
    else {
        state.pending_rps_bets.remove(&key);
        return;
    };

    if let Some(reason) = check_block_reason(state, chat_id, uid, &data).await {
        state.pending_rps_bets.remove(&key);
        let plain = reason.replace("<b>", "").replace("</b>", "");
        let _ = bot.answer_callback_query(&cb.id, Some(&plain), true).await;
        return;
    }

    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, uid, -bet, Some(CREDIT_LIMIT))
            .await,
        Ok(Some(_))
    ) {
        state.pending_rps_bets.remove(&key);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств для этой ставки!"), true)
            .await;
        return;
    }

    let intro = intro_text(&full_name, bet);
    let kb = rps_keyboard(bet, uid);
    let edit_res = bot
        .edit_message_text(
            EditMessageTextParams::new(chat_id, msg.message_id, &intro).markup(Some(kb.clone())),
        )
        .await;
    let game_mid = if edit_res.is_ok() {
        msg.message_id
    } else if let Ok(sent) = bot
        .send_message(SendMessageParams::new(chat_id, intro).markup(Some(kb)))
        .await
    {
        sent.message_id
    } else {
        state.pending_rps_bets.remove(&key);
        let _ = state.user_mgr.update_user_balance(chat_id, uid, bet, None).await;
        return;
    };

    purge_stale_games(state);
    state.active_rps_games.insert(
        (chat_id, game_mid),
        RpsGame {
            uid,
            bet,
            ts: now_secs(),
        },
    );
    state.pending_rps_bets.remove(&key);
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cb_rps_play(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split(':').collect();
    if parts.len() < 4 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let Ok(bet) = parts[1].parse::<i64>() else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    let Ok(uid) = parts[2].parse::<i64>() else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    let player_move = parts[3];

    if cb.from.id != uid {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Это не ваша игра!"), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⌛ Сообщение устарело."), true)
            .await;
        return;
    };
    if !matches!(player_move, "r" | "s" | "p") {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let removed = state.active_rps_games.remove(&(chat_id, msg.message_id));
    let Some((_, game)) = removed else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⌛ Игра не найдена или уже завершена."), true)
            .await;
        return;
    };
    if game.uid != user_id || game.bet != bet {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⌛ Игра не найдена или уже завершена."), true)
            .await;
        return;
    }

    let full_name = escape_html(&cb.from.full_name());
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    else {
        return;
    };

    let (new_ai_mem, report) = play_round(data.get("ai_memory"), "rps", player_move);
    let _ = state
        .user_mgr
        .update_user_field(chat_id, user_id, "ai_memory", new_ai_mem)
        .await;

    let is_vip = data
        .get("is_vip")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let mut vip_bonus = 0_i64;
    let (delta, outcome_text) = match report.outcome {
        -1 => {
            let mut profit = bet;
            if is_vip {
                vip_bonus = (bet as f64 * VIP_PROFIT_BONUS_PCT) as i64;
                profit += vip_bonus;
            }
            let _ = state
                .user_mgr
                .update_user_balance(chat_id, user_id, bet + profit, None)
                .await;
            (profit, "🎉 <b>ВЫ ВЫИГРАЛИ!</b>")
        }
        1 => (-bet, "💀 <b>ИИ ОБЫГРАЛ ВАС!</b>"),
        _ => {
            let _ = state
                .user_mgr
                .update_user_balance(chat_id, user_id, bet, None)
                .await;
            (0, "🤝 <b>НИЧЬЯ!</b>")
        }
    };

    if bot
        .edit_message_text(EditMessageTextParams::new(
            chat_id,
            msg.message_id,
            "⏳ <i>ИИ анализирует ваш паттерн и просчитывает вероятность...</i>",
        ))
        .await
        .is_ok()
    {
        tokio::time::sleep(Duration::from_millis(AI_THINK_DELAY_MS)).await;
    }

    let delta_str = if delta > 0 {
        format!("+{}", format_spaces(delta))
    } else {
        format_spaces(delta)
    };
    let vip_line = if vip_bonus > 0 {
        format!("\n👑 VIP-бонус: +{} сыроежек", format_spaces(vip_bonus))
    } else {
        String::new()
    };
    let st_line = streak_line(report.streak);
    let streak_suffix = if st_line.is_empty() {
        String::new()
    } else {
        format!("\n{st_line}")
    };
    let profile_desc = translate_profile(&report.profile);
    let conf_pct = (report.confidence * 100.0).round() as i64;
    let wr_pct = (report.winrate_ai * 100.0).round() as i64;

    let result_text = format!(
        "🪨✂️🧻 <b>Камень-Ножницы-Бумага</b>\n\
         {SEPARATOR}\n\
         🤖 <b>Ход ИИ:</b> {}\n\
         👤 <b>Ваш ход:</b> {}\n\
         {SEPARATOR}\n\
         💰 Ставка: <b>{}</b> сыр.\n\
         ✨ {outcome_text}\n\
         📈 Изменение баланса: <b>{delta_str}</b>{vip_line}\n\
         {SEPARATOR}\n\
         🧠 <b>Анализ вашего стиля ИИ:</b>\n\
         • Ваш профиль: <b>{profile_desc}</b>\n\
         • Уверенность ИИ в вашем ходе: <b>{conf_pct}%</b>\n\
         • Точность прогнозов ИИ: <b>{wr_pct}%</b>\n\
         • Сыграно раундов: <b>{}</b> (ИИ: {} | Вы: {}){streak_suffix}",
        move_label(&report.ai_move),
        move_label(player_move),
        format_spaces(bet),
        report.n,
        report.ai_wins,
        report.player_wins,
    );

    let kb = post_game_keyboard(bet, user_id);
    if bot
        .edit_message_text(
            EditMessageTextParams::new(chat_id, msg.message_id, &result_text)
                .markup(Some(kb.clone())),
        )
        .await
        .is_err()
    {
        let _ = bot
            .send_message(SendMessageParams::new(chat_id, result_text).markup(Some(kb)))
            .await;
    }
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cmd_rps_stats(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let full_name = escape_html(&user.full_name());
    let Ok(data) = state
        .user_mgr
        .get_user_data(
            message.chat.id,
            user.id,
            Some(&full_name),
            user.username.as_deref(),
        )
        .await
    else {
        return;
    };
    let stats = get_ai_stats(data.get("ai_memory"), "rps");
    let _ = bot
        .send_message(
            SendMessageParams::new(message.chat.id, render_stats(&full_name, &stats))
                .reply_to(message.message_id),
        )
        .await;
}

pub async fn cb_rps_stats(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let Some(uid) = data_str.split(':').nth(1).and_then(|s| s.parse::<i64>().ok()) else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    if cb.from.id != uid {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Это не ваша игра!"), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⌛ Сообщение устарело."), true)
            .await;
        return;
    };
    let full_name = escape_html(&cb.from.full_name());
    let Ok(data) = state
        .user_mgr
        .get_user_data(msg.chat.id, uid, Some(&full_name), cb.from.username.as_deref())
        .await
    else {
        return;
    };
    let stats = get_ai_stats(data.get("ai_memory"), "rps");
    let _ = bot
        .send_html(msg.chat.id, render_stats(&full_name, &stats))
        .await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cmd_rps_reset(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let full_name = escape_html(&user.full_name());
    let _ = state
        .user_mgr
        .get_user_data(
            message.chat.id,
            user.id,
            Some(&full_name),
            user.username.as_deref(),
        )
        .await;
    let _ = state
        .user_mgr
        .update_user_field(message.chat.id, user.id, "ai_memory", reset_ai_memory())
        .await;
    let _ = bot
        .send_message(
            SendMessageParams::new(
                message.chat.id,
                "🧠 <b>Память ИИ успешно сброшена!</b> Теперь ИИ начнёт обучаться вашему поведению с нуля.",
            )
            .reply_to(message.message_id),
        )
        .await;
}

#[cfg(test)]
mod tests {
    use super::parse_bet;

    #[test]
    fn parses_rps_bets() {
        assert_eq!(parse_bet("100").unwrap(), 100);
        assert_eq!(parse_bet("5к").unwrap(), 5_000);
        assert_eq!(parse_bet("2kk").unwrap(), 2_000_000);
        assert_eq!(parse_bet("1.5m").unwrap(), 1_500_000);
        assert!(parse_bet("50").is_err());
        assert!(parse_bet("abc").is_err());
    }
}
