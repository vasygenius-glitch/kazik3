use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageReplyMarkupParams, EditMessageTextParams,
    InlineKeyboardBuilder, InlineKeyboardMarkup, Message, SendMessageParams,
};
use rand::seq::SliceRandom;
use rand::Rng;

use crate::casino_utils::ask_casino_confirmation;
use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::state::{AppState, CupsDifficultyInfo, CupsGame, CupsPlayerStats};
use crate::utils::format_spaces;

pub const MIN_BET: i64 = 10;
pub const MAX_BET: i64 = 1_000_000;
pub const CREDIT_LIMIT: i64 = -5_000;
const VIP_PROFIT_BONUS_PCT: f64 = 0.10;
const COOLDOWN_SECS: f64 = 1.2;
const GAME_TIMEOUT_SECS: u64 = 90;

pub const DIFFICULTIES: &[CupsDifficultyInfo] = &[
    CupsDifficultyInfo {
        code: "easy",
        title: "Easy",
        emoji: "🟢",
        cups: 3,
        balls: 1,
        multiplier: 2.7,
        base_win_chance: 35,
        description: "3 наперстка, 1 шарик. Классика жанра.",
    },
    CupsDifficultyInfo {
        code: "medium",
        title: "Medium",
        emoji: "🟡",
        cups: 4,
        balls: 1,
        multiplier: 3.6,
        base_win_chance: 27,
        description: "4 наперстка, 1 шарик. Внимательнее!",
    },
    CupsDifficultyInfo {
        code: "hard",
        title: "Hard",
        emoji: "🔴",
        cups: 5,
        balls: 1,
        multiplier: 4.5,
        base_win_chance: 20,
        description: "5 наперстков, 1 шарик. Только для смелых.",
    },
    CupsDifficultyInfo {
        code: "crazy",
        title: "Crazy",
        emoji: "🤪",
        cups: 3,
        balls: 2,
        multiplier: 1.4,
        base_win_chance: 58,
        description: "3 наперстка, 2 шарика. Меньше приз, выше шанс.",
    },
];

pub fn find_difficulty(code: &str) -> &'static CupsDifficultyInfo {
    DIFFICULTIES
        .iter()
        .find(|d| d.code == code)
        .unwrap_or(&DIFFICULTIES[0])
}

pub fn parse_difficulty(args: &str) -> Option<&'static str> {
    let second = args.split_whitespace().nth(1)?;
    let lower = second.trim().to_lowercase();
    if DIFFICULTIES.iter().any(|d| d.code == lower) {
        return Some(find_difficulty(&lower).code);
    }
    match lower.as_str() {
        "лёгкий" | "легкий" | "простой" | "ез" => Some("easy"),
        "средний" | "норм" | "норма" => Some("medium"),
        "сложный" | "тяжёлый" | "тяжелый" | "хард" => Some("hard"),
        "безумный" | "крейзи" | "сумасшедший" => Some("crazy"),
        _ => None,
    }
}

pub fn parse_bet(args: &str) -> Result<i64, String> {
    let first = args.split_whitespace().next().unwrap_or("");
    if first.is_empty() {
        return Err(
            "Укажите ставку: <code>/cups 100</code>\nИли сразу с режимом: <code>/cups 100 hard</code>"
                .to_string(),
        );
    }
    let mut raw = first.to_lowercase().replace(['_', ' '], "");
    let mut mult = 1_i64;
    if raw.ends_with("кк") {
        mult = 1_000_000;
        raw = raw.trim_end_matches("кк").to_string();
    } else if raw.ends_with('m') || raw.ends_with('м') {
        mult = 1_000_000;
        raw.pop();
    } else if raw.ends_with('k') || raw.ends_with('к') {
        mult = 1_000;
        raw.pop();
    }
    let num: f64 = raw
        .replace(',', ".")
        .parse()
        .map_err(|_| "Ставка должна быть числом. Пример: <code>/cups 100</code>".to_string())?;
    let val = (num * mult as f64) as i64;
    if val < MIN_BET {
        return Err(format!("Минимальная ставка — {MIN_BET} сыроежек."));
    }
    if val > MAX_BET {
        return Err(format!(
            "Максимальная ставка — {} сыроежек.",
            format_spaces(MAX_BET)
        ));
    }
    Ok(val)
}

fn check_cooldown(state: &AppState, chat_id: i64, user_id: i64) -> Option<f64> {
    let now = now_secs();
    let key = (chat_id, user_id);
    if let Some(last) = state.cups_cooldowns.get(&key) {
        let rem = (*last + COOLDOWN_SECS) - now;
        if rem > 0.0 {
            return Some(rem);
        }
    }
    state.cups_cooldowns.insert(key, now);
    None
}

fn difficulty_keyboard(bet: i64, user_id: i64) -> InlineKeyboardMarkup {
    let mut b = InlineKeyboardBuilder::new();
    for d in DIFFICULTIES {
        b = b.button(
            format!("{} {} ×{}", d.emoji, d.title, d.multiplier),
            format!("cups_diff|{bet}|{}|{user_id}", d.code),
        );
    }
    b.button("❌ Отмена", format!("cups_cancel|{bet}|{user_id}"))
        .adjust_rows(&[2, 2, 1])
        .as_markup()
}

fn cups_keyboard(game_id: &str, cup_count: usize) -> InlineKeyboardMarkup {
    let mut b = InlineKeyboardBuilder::new();
    for i in 0..cup_count {
        b = b.button(format!("🪣 {}", i + 1), format!("cups|{game_id}|{i}"));
    }
    let cols = if cup_count <= 3 {
        3
    } else if cup_count == 4 {
        4
    } else {
        5
    };
    b.adjust(cols).as_markup()
}

fn play_again_keyboard(bet: i64, diff_code: &str, user_id: i64) -> InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button(
            "🔁 Ещё раз",
            format!("cups_again|{bet}|{diff_code}|{user_id}"),
        )
        .button(
            "2️⃣ Удвоить",
            format!("cups_again|{}|{diff_code}|{user_id}", bet * 2),
        )
        .button("🎲 Сменить режим", format!("cups_pick|{bet}|{user_id}"))
        .adjust_rows(&[2, 1])
        .as_markup()
}

fn hidden_row(n: usize) -> String {
    vec!["🪣"; n].join("  ")
}

fn shuffle_frame(n: usize, active_indices: &[usize]) -> String {
    let mut cells = vec!["🪣"; n];
    for &idx in active_indices {
        if idx < n {
            cells[idx] = "🔄";
        }
    }
    cells.join("  ")
}

fn reveal_row(n: usize, winning: &[usize], chosen: Option<usize>, reveal_all: bool) -> String {
    (0..n)
        .map(|i| {
            if reveal_all {
                if winning.contains(&i) {
                    "🔴"
                } else {
                    "🪣"
                }
            } else if chosen == Some(i) {
                if winning.contains(&i) {
                    "🔴"
                } else {
                    "⬜"
                }
            } else {
                "🪣"
            }
        })
        .collect::<Vec<_>>()
        .join("  ")
}

pub fn force_winning_position(chosen: usize, total: usize, balls: usize) -> Vec<usize> {
    let mut result = vec![chosen];
    let mut others: Vec<usize> = (0..total).filter(|&i| i != chosen).collect();
    {
        let mut rng = rand::thread_rng();
        others.shuffle(&mut rng);
    }
    for o in others {
        if result.len() >= balls {
            break;
        }
        result.push(o);
    }
    result.sort_unstable();
    result
}

pub fn force_losing_position(chosen: usize, total: usize, balls: usize) -> Vec<usize> {
    let mut candidates: Vec<usize> = (0..total).filter(|&i| i != chosen).collect();
    {
        let mut rng = rand::thread_rng();
        candidates.shuffle(&mut rng);
    }
    let mut out: Vec<usize> = candidates.into_iter().take(balls).collect();
    out.sort_unstable();
    out
}

pub fn calculate_payout(bet: i64, multiplier: f64, won: bool, is_vip: bool) -> (i64, i64) {
    if !won {
        return (0, 0);
    }
    let gross = (bet as f64 * multiplier).round() as i64;
    let mut profit = gross - bet;
    let mut vip_bonus = 0_i64;
    if is_vip {
        vip_bonus = (profit as f64 * VIP_PROFIT_BONUS_PCT).round() as i64;
        profit += vip_bonus;
    }
    (profit.max(0), vip_bonus)
}

fn record_stats(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    bet: i64,
    profit_or_bet: i64,
    won: bool,
    diff_code: &str,
) -> CupsPlayerStats {
    let mut entry = state
        .cups_stats
        .entry((chat_id, user_id))
        .or_insert_with(|| CupsPlayerStats {
            last_difficulty: "easy".to_string(),
            ..Default::default()
        });
    let st = entry.value_mut();
    st.games += 1;
    st.total_bet += bet;
    st.last_difficulty = diff_code.to_string();
    if won {
        st.wins += 1;
        st.total_won += profit_or_bet;
        st.biggest_win = st.biggest_win.max(profit_or_bet);
        st.current_streak = if st.current_streak >= 0 {
            st.current_streak + 1
        } else {
            1
        };
        st.best_streak = st.best_streak.max(st.current_streak);
    } else {
        st.losses += 1;
        st.total_lost += bet;
        st.biggest_loss = st.biggest_loss.max(bet);
        st.current_streak = if st.current_streak <= 0 {
            st.current_streak - 1
        } else {
            -1
        };
        st.worst_streak = st.worst_streak.min(st.current_streak);
    }
    st.clone()
}

fn build_header(game: &CupsGame) -> String {
    let d = game.difficulty;
    format!(
        "🪣 <b>Наперстки</b> — {} {}\n\
         Игрок: {}\n\
         Ставка: <b>{}</b> | Множитель: ×{}",
        d.emoji,
        d.title,
        game.full_name,
        format_spaces(game.bet),
        d.multiplier
    )
}

async fn offer_difficulty(bot: &BotClient, chat_id: i64, user_id: i64, full_name: &str, bet: i64) {
    let mut lines = vec![
        "🪣 <b>Игра в наперстки</b>".to_string(),
        format!("Игрок: {full_name}"),
        format!("Ставка: <b>{}</b> сыроежек", format_spaces(bet)),
        String::new(),
        "Выбери уровень сложности:".to_string(),
        String::new(),
    ];
    for d in DIFFICULTIES {
        lines.push(format!(
            "{} <b>{}</b> — {} нап./{} шар., ×{}\n   <i>{}</i>",
            d.emoji,
            d.title,
            d.cups,
            d.balls,
            d.multiplier,
            escape_html(d.description)
        ));
    }
    let _ = bot
        .send_message(
            SendMessageParams::new(chat_id, lines.join("\n"))
                .markup(Some(difficulty_keyboard(bet, user_id))),
        )
        .await;
}

pub async fn cmd_cups(state: &AppState, bot: &BotClient, message: &Message, args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());

    if let Some(rem) = check_cooldown(state, chat_id, user_id) {
        let _ = bot
            .send_message(
                SendMessageParams::new(chat_id, format!("⏳ Подождите {rem:.1} с перед новой игрой."))
                    .reply_to(message.message_id),
            )
            .await;
        return;
    }

    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), user.username.as_deref())
        .await
    else {
        return;
    };
    if data
        .get("is_banned")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        let _ = bot
            .send_html(chat_id, "🚫 Вы забанены и не можете играть.")
            .await;
        return;
    }

    let active =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data))
            .await;
    if active.iter().any(|d| d == "gonorrhea") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Гонорея</b>: Крупье брезгует пускать тебя за стол. Игра запрещена!",
            )
            .await;
        return;
    }
    if active.iter().any(|d| d == "rabies") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Бешенство</b>: Вы пугаете других игроков. Лечитесь!",
            )
            .await;
        return;
    }

    let bet = match parse_bet(args) {
        Ok(b) => b,
        Err(e) => {
            let _ = bot.send_html(chat_id, e).await;
            return;
        }
    };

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

    if let Some(code) = parse_difficulty(args) {
        let tag = format!("cups_{code}");
        ask_casino_confirmation(bot, message, &tag, bet, None).await;
        return;
    }

    offer_difficulty(bot, chat_id, user_id, &full_name, bet).await;
}

pub async fn cb_cups_diff(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split('|').collect();
    if parts.len() < 3 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    if let Some(owner_id) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) {
        if cb.from.id != owner_id {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваша игра!"), true)
                .await;
            return;
        }
    }
    let Ok(bet) = parts[1].parse::<i64>() else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Некорректная ставка."), true)
            .await;
        return;
    };
    let code = parts[2];
    let Some(diff) = DIFFICULTIES.iter().find(|d| d.code == code) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Неизвестный режим."), true)
            .await;
        return;
    };

    let Some(msg) = &cb.message else { return };
    let _ = bot.delete_message(msg.chat.id, msg.message_id).await;
    let mut synthetic_msg = msg.clone();
    synthetic_msg.from = Some(cb.from.clone());
    let tag = format!("cups_{}", diff.code);
    ask_casino_confirmation(bot, &synthetic_msg, &tag, bet, None).await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
    let _ = state;
}

pub async fn cb_cups_cancel(bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split('|').collect();
    if let Some(owner_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) {
        if cb.from.id != owner_id {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваша игра!"), true)
                .await;
            return;
        }
    }
    if let Some(msg) = &cb.message {
        let _ = bot.delete_message(msg.chat.id, msg.message_id).await;
    }
    let _ = bot
        .answer_callback_query(&cb.id, Some("Игра отменена."), false)
        .await;
}

pub async fn cb_cups_pick(bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split('|').collect();
    if parts.len() < 2 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    if let Some(owner_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) {
        if cb.from.id != owner_id {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваша игра!"), true)
                .await;
            return;
        }
    }
    let Ok(bet) = parts[1].parse::<i64>() else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    let Some(msg) = &cb.message else { return };
    let _ = bot.delete_message(msg.chat.id, msg.message_id).await;
    let full_name = escape_html(&cb.from.full_name());
    offer_difficulty(bot, msg.chat.id, cb.from.id, &full_name, bet).await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cb_cups_again(state: &Arc<AppState>, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split('|').collect();
    if parts.len() < 3 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    if let Some(owner_id) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) {
        if cb.from.id != owner_id {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваша игра!"), true)
                .await;
            return;
        }
    }
    let Ok(bet) = parts[1].parse::<i64>() else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    if !(MIN_BET..=MAX_BET).contains(&bet) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ставка вне диапазона!"), true)
            .await;
        return;
    }
    let diff = find_difficulty(parts[2]);
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let full_name = escape_html(&cb.from.full_name());

    if let Some(rem) = check_cooldown(state, chat_id, user_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some(&format!("Подождите {rem:.1} с")), false)
            .await;
        return;
    }

    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    else {
        return;
    };
    if data
        .get("is_banned")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Вы забанены."), true)
            .await;
        return;
    }
    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, user_id, -bet, Some(CREDIT_LIMIT))
            .await,
        Ok(Some(_))
    ) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств!"), true)
            .await;
        return;
    }

    let _ = bot
        .edit_message_reply_markup(EditMessageReplyMarkupParams {
            chat_id,
            message_id: msg.message_id,
            reply_markup: None,
        })
        .await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
    spawn_cups_game(
        Arc::clone(state),
        chat_id,
        user_id,
        full_name,
        bet,
        diff,
    )
    .await;
}

pub async fn cb_cups_confirm(state: &Arc<AppState>, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else { return };
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split('_').collect();

    // Format: cas_conf_cups_<diff>_<bet>_<uid>  OR legacy cas_conf_cups_<bet>_<uid>
    let (diff, bet, owner_id) = if parts.len() >= 5 && DIFFICULTIES.iter().any(|d| d.code == parts[3])
    {
        let d = find_difficulty(parts[3]);
        let Some(b) = parts.get(4).and_then(|s| s.parse::<i64>().ok()) else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Ошибка ставки."), true)
                .await;
            return;
        };
        let o = parts.get(5).and_then(|s| s.parse::<i64>().ok());
        (d, b, o)
    } else if parts.len() >= 4 {
        let Some(b) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Ошибка ставки."), true)
                .await;
            return;
        };
        let o = parts.get(4).and_then(|s| s.parse::<i64>().ok());
        (find_difficulty("easy"), b, o)
    } else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ошибка ставки."), true)
            .await;
        return;
    };

    if let Some(oid) = owner_id {
        if cb.from.id != oid {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⛔ Это не ваша игра!"), true)
                .await;
            return;
        }
    }

    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let msg_id = msg.message_id;

    if !state.confirm_locks.try_acquire(chat_id, msg_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ваша ставка уже обрабатывается..."), true)
            .await;
        return;
    }

    let full_name = escape_html(&cb.from.full_name());
    if let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    {
        if data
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

    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, user_id, -bet, Some(CREDIT_LIMIT))
            .await,
        Ok(Some(_))
    ) {
        state.confirm_locks.release(chat_id, msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств!"), true)
            .await;
        return;
    }

    let _ = bot.delete_message(chat_id, msg_id).await;
    state.confirm_locks.release(chat_id, msg_id);
    let _ = bot.answer_callback_query(&cb.id, None, false).await;

    spawn_cups_game(
        Arc::clone(state),
        chat_id,
        user_id,
        full_name,
        bet,
        diff,
    )
    .await;
}

async fn spawn_cups_game(
    state: Arc<AppState>,
    chat_id: i64,
    user_id: i64,
    full_name: String,
    bet: i64,
    diff: &'static CupsDifficultyInfo,
) {
    let (winning, rand_tag) = {
        let mut rng = rand::thread_rng();
        let mut pool: Vec<usize> = (0..diff.cups).collect();
        pool.shuffle(&mut rng);
        let mut w: Vec<usize> = pool.into_iter().take(diff.balls).collect();
        w.sort_unstable();
        (w, rng.gen_range(1000..=9999))
    };
    let ms = (now_secs() * 1000.0) as i64;
    let game_id = format!("{chat_id}-{user_id}-{ms}-{rand_tag}");
    let cancel_flag = Arc::new(AtomicBool::new(false));

    let mut game = CupsGame {
        game_id: game_id.clone(),
        chat_id,
        user_id,
        full_name,
        bet,
        difficulty: diff,
        winning_cups: winning,
        message_id: None,
        created_at: now_secs(),
        finished: false,
        cancel_flag: Arc::clone(&cancel_flag),
    };

    let header = build_header(&game);
    let plural_balls = diff.balls > 1;
    let intro_text = format!(
        "{header}\n\
         [ {} ]\n\n\
         <i>Шарик{} спрятан{} под наперстком{}. Готовлю стол…</i>",
        hidden_row(diff.cups),
        if plural_balls { "и" } else { "" },
        if plural_balls { "ы" } else { "" },
        if plural_balls { "ами" } else { "" }
    );

    let Ok(sent) = state.bot.send_html(chat_id, intro_text).await else {
        return;
    };
    let sent_id = sent.message_id;
    game.message_id = Some(sent_id);
    state.active_cups_games.insert(game_id.clone(), game);

    let state_anim = Arc::clone(&state);
    let gid_anim = game_id.clone();
    tokio::spawn(async move {
        let frames = 4_usize;
        let n = diff.cups;
        for step in 0..frames {
            if cancel_flag.load(Ordering::SeqCst) {
                return;
            }
            let active_cnt = if step < frames / 2 { 1 } else { 2 };
            let indices = {
                let mut rng = rand::thread_rng();
                let mut pool: Vec<usize> = (0..n).collect();
                pool.shuffle(&mut rng);
                pool.into_iter().take(active_cnt).collect::<Vec<_>>()
            };
            let frame_text = format!(
                "{header}\n\
                 [ {} ]\n\n\
                 <i>Кручу-верчу, запутать хочу… ({}/{frames})</i>",
                shuffle_frame(n, &indices),
                step + 1
            );
            let _ = state_anim
                .bot
                .edit_message_text(EditMessageTextParams::new(chat_id, sent_id, frame_text))
                .await;
            tokio::time::sleep(Duration::from_millis(240)).await;
        }
        if cancel_flag.load(Ordering::SeqCst) {
            return;
        }
        let ready_text = format!(
            "{header}\n\
             [ {} ]\n\n\
             Шарик{} спрятан{} ✅\n\
             <b>Выбирайте наперсток!</b>",
            hidden_row(n),
            if plural_balls { "и" } else { "" },
            if plural_balls { "ы" } else { "" },
        );
        let _ = state_anim
            .bot
            .edit_message_text(
                EditMessageTextParams::new(chat_id, sent_id, ready_text)
                    .markup(Some(cups_keyboard(&gid_anim, n))),
            )
            .await;
    });

    let state_timeout = Arc::clone(&state);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(GAME_TIMEOUT_SECS)).await;
        if let Some((_, g)) = state_timeout.active_cups_games.remove(&game_id) {
            if !g.finished {
                g.cancel_flag.store(true, Ordering::SeqCst);
                let _ = state_timeout
                    .user_mgr
                    .update_user_balance(g.chat_id, g.user_id, g.bet, None)
                    .await;
            }
        }
    });
}

pub async fn cb_cups_choice(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split('|').collect();
    if parts.len() != 3 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let game_id = parts[1];
    let Ok(chosen) = parts[2].parse::<usize>() else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };

    let Some(msg) = &cb.message else { return };

    // Validate ownership & existence before removing
    {
        let Some(g) = state.active_cups_games.get(game_id) else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Эта игра уже завершена или не найдена."), true)
                .await;
            let _ = bot
                .edit_message_reply_markup(EditMessageReplyMarkupParams {
                    chat_id: msg.chat.id,
                    message_id: msg.message_id,
                    reply_markup: None,
                })
                .await;
            return;
        };
        if cb.from.id != g.user_id {
            let _ = bot
                .answer_callback_query(&cb.id, Some("🚫 Это не ваша игра!"), true)
                .await;
            return;
        }
        if chosen >= g.difficulty.cups {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Некорректный наперсток."), true)
                .await;
            return;
        }
    }

    let Some((_, mut game)) = state.active_cups_games.remove(game_id) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Игра уже завершена."), true)
            .await;
        return;
    };
    game.finished = true;
    game.cancel_flag.store(true, Ordering::SeqCst);

    let _ = bot.answer_callback_query(&cb.id, None, false).await;
    let _ = bot
        .edit_message_reply_markup(EditMessageReplyMarkupParams {
            chat_id: msg.chat.id,
            message_id: msg.message_id,
            reply_markup: None,
        })
        .await;

    let chat_id = game.chat_id;
    let user_id = game.user_id;
    let diff = game.difficulty;
    let header = build_header(&game);

    // Lift animation frames
    let mut cells = vec!["🪣"; diff.cups];
    cells[chosen] = "🫳";
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(
            chat_id,
            msg.message_id,
            format!(
                "{header}\n[ {} ]\n\n<i>Поднимаем наперсток №{}…</i>",
                cells.join("  "),
                chosen + 1
            ),
        ))
        .await;
    tokio::time::sleep(Duration::from_millis(250)).await;

    let partial = reveal_row(diff.cups, &game.winning_cups, Some(chosen), false);
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(
            chat_id,
            msg.message_id,
            format!("{header}\n[ {partial} ]\n\n<i>А под ним…</i>"),
        ))
        .await;
    tokio::time::sleep(Duration::from_millis(250)).await;

    let is_creator = state.config.creator_ids.contains(&user_id);
    let won = if is_creator {
        true
    } else {
        let chance = state
            .chances
            .get_user_win_chance(
                &state.config,
                &state.db,
                &state.cache,
                &state.user_mgr,
                chat_id,
                user_id,
                "cups",
                diff.base_win_chance,
            )
            .await;
        let roll = {
            let mut rng = rand::thread_rng();
            rng.gen_range(1..=100)
        };
        roll <= chance
    };

    let winning_final = if won {
        force_winning_position(chosen, diff.cups, diff.balls)
    } else {
        force_losing_position(chosen, diff.cups, diff.balls)
    };

    let is_vip = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&game.full_name), cb.from.username.as_deref())
        .await
        .ok()
        .and_then(|d| d.get("is_vip").and_then(|v| v.as_bool()))
        .unwrap_or(false);

    let (profit, vip_bonus) = calculate_payout(game.bet, diff.multiplier, won, is_vip);
    let stats = record_stats(
        state,
        chat_id,
        user_id,
        game.bet,
        if won { profit } else { game.bet },
        won,
        diff.code,
    );

    if won {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, game.bet + profit, None)
            .await;
    }

    let result_text = if won {
        let vip_line = if vip_bonus > 0 {
            format!(
                "\n👑 VIP-бонус: +{} (10% к прибыли)",
                format_spaces(vip_bonus)
            )
        } else {
            String::new()
        };
        let streak_line = if stats.current_streak >= 2 {
            let emoji = if stats.current_streak >= 3 {
                "🔥"
            } else {
                "✨"
            };
            format!("\n{emoji} Серия побед: <b>{}</b>", stats.current_streak)
        } else {
            String::new()
        };
        format!(
            "✨ <b>ПОБЕДА!</b> ✨\n\
             Режим: {} {} (×{})\n\n\
             Вы открыли наперсток №{} — и нашли шарик!\n\
             Чистая прибыль: <b>+{}</b> сыроежек\n\
             К возврату: <b>{}</b> сыроежек{}{}\n\n\
             <i>Игр сегодня: {} | Побед: {} | Поражений: {}</i>",
            diff.emoji,
            diff.title,
            diff.multiplier,
            chosen + 1,
            format_spaces(profit),
            format_spaces(game.bet + profit),
            vip_line,
            streak_line,
            stats.games,
            stats.wins,
            stats.losses
        )
    } else {
        let winning_str = winning_final
            .iter()
            .map(|w| (w + 1).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let streak_line = if stats.current_streak <= -3 {
            format!("\n💀 Серия поражений: <b>{}</b>", stats.current_streak.abs())
        } else {
            String::new()
        };
        format!(
            "💀 <b>Проигрыш</b>\n\
             Режим: {} {} (×{})\n\n\
             Вы выбрали наперсток №{}, а шарик был под №{}.\n\
             Потеряно: <b>−{}</b> сыроежек{}\n\n\
             <i>Игр сегодня: {} | Побед: {} | Поражений: {}</i>",
            diff.emoji,
            diff.title,
            diff.multiplier,
            chosen + 1,
            winning_str,
            format_spaces(game.bet),
            streak_line,
            stats.games,
            stats.wins,
            stats.losses
        )
    };

    let full_row = reveal_row(diff.cups, &winning_final, Some(chosen), true);
    let final_msg = format!("{header}\n[ {full_row} ]\n\n{result_text}");
    let _ = bot
        .edit_message_text(
            EditMessageTextParams::new(chat_id, msg.message_id, final_msg)
                .markup(Some(play_again_keyboard(game.bet, diff.code, user_id))),
        )
        .await;
}

pub async fn cb_cups_balance(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else { return };
    let full_name = escape_html(&cb.from.full_name());
    let bal = state
        .user_mgr
        .get_user_data(
            msg.chat.id,
            cb.from.id,
            Some(&full_name),
            cb.from.username.as_deref(),
        )
        .await
        .ok()
        .and_then(|d| d.get("balance").and_then(|v| v.as_i64()))
        .unwrap_or(0);
    let _ = bot
        .answer_callback_query(
            &cb.id,
            Some(&format!("💰 Ваш баланс: {} сыроежек", format_spaces(bal))),
            true,
        )
        .await;
}

pub async fn cmd_cups_stats(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());
    let st = state
        .cups_stats
        .get(&(chat_id, user_id))
        .map(|s| s.clone())
        .unwrap_or_else(|| CupsPlayerStats {
            last_difficulty: "easy".to_string(),
            ..Default::default()
        });
    if st.games == 0 {
        let _ = bot
            .send_message(
                SendMessageParams::new(chat_id, format!("📊 {full_name}, вы ещё не играли в наперстки."))
                    .reply_to(message.message_id),
            )
            .await;
        return;
    }
    let wr = (st.wins as f64 / st.games as f64) * 100.0;
    let net = st.total_won - st.total_lost;
    let sign = if net >= 0 { "+" } else { "" };
    let streak_word = if st.current_streak > 0 {
        "побед"
    } else {
        "поражений"
    };
    let last_diff = find_difficulty(&st.last_difficulty);
    let text = format!(
        "📊 <b>Статистика наперстков</b>\nИгрок: {full_name}\n\n\
         🎮 Игр сыграно: <b>{}</b>\n\
         ✅ Побед: <b>{}</b> ({wr:.1}%)\n\
         ❌ Поражений: <b>{}</b>\n\n\
         💰 Поставлено: <b>{}</b>\n\
         💚 Выиграно: <b>{}</b>\n\
         💔 Проиграно: <b>{}</b>\n\
         📈 Чистый итог: <b>{sign}{}</b>\n\n\
         🏆 Лучший выигрыш: <b>{}</b>\n\
         🪦 Худший проигрыш: <b>{}</b>\n\n\
         🔥 Лучшая серия побед: <b>{}</b>\n\
         💀 Худшая серия поражений: <b>{}</b>\n\
         ⏳ Текущая серия {streak_word}: <b>{}</b>\n\n\
         🎲 Последний режим: <b>{} {}</b>",
        st.games,
        st.wins,
        st.losses,
        format_spaces(st.total_bet),
        format_spaces(st.total_won),
        format_spaces(st.total_lost),
        format_spaces(net),
        format_spaces(st.biggest_win),
        format_spaces(st.biggest_loss),
        st.best_streak,
        st.worst_streak.abs(),
        st.current_streak.abs(),
        last_diff.emoji,
        last_diff.title
    );
    let _ = bot
        .send_message(SendMessageParams::new(chat_id, text).reply_to(message.message_id))
        .await;
}

pub async fn cmd_cups_help(bot: &BotClient, message: &Message) {
    let mut lines = vec![
        "🪣 <b>Как играть в наперстки</b>".to_string(),
        String::new(),
        "Сделайте ставку: <code>/cups 100</code>".to_string(),
        "Или сразу с режимом: <code>/cups 100 hard</code>".to_string(),
        String::new(),
        "<b>Доступные режимы:</b>".to_string(),
    ];
    for d in DIFFICULTIES {
        lines.push(format!(
            "• {} <b>{}</b> — {} нап./{} шар., ×{}\n   <i>{}</i>",
            d.emoji,
            d.title,
            d.cups,
            d.balls,
            d.multiplier,
            escape_html(d.description)
        ));
    }
    lines.extend([
        String::new(),
        format!("<b>Минимальная ставка:</b> {MIN_BET} сыроежек"),
        format!("<b>Максимальная ставка:</b> {}", format_spaces(MAX_BET)),
        format!("<b>Кредитный лимит:</b> {}", format_spaces(CREDIT_LIMIT)),
        String::new(),
        "👑 <b>VIP:</b> +10% к чистой прибыли".to_string(),
        "🏦 <b>Банкиры:</b> платят налог 50% с прибыли".to_string(),
        String::new(),
        "Доп. команды: /cups_stats, /cups_top".to_string(),
    ]);
    let _ = bot
        .send_message(
            SendMessageParams::new(message.chat.id, lines.join("\n")).reply_to(message.message_id),
        )
        .await;
}

pub async fn cmd_cups_top(state: &AppState, bot: &BotClient, message: &Message) {
    let chat_id = message.chat.id;
    let mut rows: Vec<(i64, CupsPlayerStats)> = state
        .cups_stats
        .iter()
        .filter(|e| e.key().0 == chat_id && e.value().games > 0)
        .map(|e| (e.key().1, e.value().clone()))
        .collect();
    if rows.is_empty() {
        let _ = bot
            .send_message(
                SendMessageParams::new(chat_id, "📊 В этом чате ещё никто не играл в наперстки.")
                    .reply_to(message.message_id),
            )
            .await;
        return;
    }
    rows.sort_by(|a, b| {
        let net_a = a.1.total_won - a.1.total_lost;
        let net_b = b.1.total_won - b.1.total_lost;
        net_b.cmp(&net_a).then_with(|| b.1.wins.cmp(&a.1.wins))
    });
    let medals = ["🥇", "🥈", "🥉"];
    let mut lines = vec!["🏆 <b>Топ игроков в наперстки</b> (по чистому итогу)\n".to_string()];
    for (i, (uid, st)) in rows.into_iter().take(10).enumerate() {
        let medal = medals.get(i).copied().unwrap_or("▫️");
        let net = st.total_won - st.total_lost;
        let sign = if net >= 0 { "+" } else { "" };
        lines.push(format!(
            "{medal} <code>{uid}</code> — {sign}{} (W:{}/L:{})",
            format_spaces(net),
            st.wins,
            st.losses
        ));
    }
    let _ = bot
        .send_message(SendMessageParams::new(chat_id, lines.join("\n")).reply_to(message.message_id))
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cups_helpers_work() {
        assert_eq!(parse_bet("100").unwrap(), 100);
        assert_eq!(parse_bet("2к").unwrap(), 2_000);
        assert_eq!(parse_difficulty("100 хард"), Some("hard"));
        assert_eq!(parse_difficulty("100 crazy"), Some("crazy"));
        assert_eq!(calculate_payout(1000, 2.7, true, false), (1700, 0));
        assert_eq!(calculate_payout(1000, 2.7, true, true), (1870, 170));
        let win_pos = force_winning_position(1, 4, 1);
        assert_eq!(win_pos, vec![1]);
        let lose_pos = force_losing_position(1, 3, 2);
        assert!(!lose_pos.contains(&1));
        assert_eq!(lose_pos.len(), 2);
    }
}
