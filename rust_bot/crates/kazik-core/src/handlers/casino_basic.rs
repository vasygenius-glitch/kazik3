use std::sync::Arc;
use std::time::Duration;

use kazik_tg::{BotClient, CallbackQuery, EditMessageTextParams, Message};
use rand::seq::SliceRandom;
use rand::Rng;

use crate::casino_utils::ask_casino_confirmation;
use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::seasons::{get_glitch_text, get_season_string};
use crate::state::AppState;
use crate::utils::{check_maintenance, schedule_delete};

const SLOTS_EMOJIS: &[&str] = &["🍒", "🍋", "🍉", "🍇", "🔔", "💎", "7️⃣"];

fn slots_frame(slots: [&str; 3], status_text: &str, bet: i64, title: &str) -> String {
    format!(
        "🏆 <b>{title}</b> 🏆\n\
         ━━━━━━━━━━━━━━━━━━━━\n\
           [ {} | {} | {} ]\n\
         ━━━━━━━━━━━━━━━━━━━━\n\
         💰 Ставка: <b>{bet}</b>\n\
         ✨ {status_text}",
        slots[0], slots[1], slots[2]
    )
}

fn roulette_frame(ball_pos: isize, status: &str, bet: i64, title: &str, guess: i64) -> String {
    let mut wheel = ["🌑"; 8];
    if ball_pos >= 0 {
        wheel[(ball_pos as usize) % 8] = "🌕";
    }
    format!(
        "🌀 <b>{title}</b> 🌀\n\
         ━━━━━━━━━━━━━━━━━━━━\n\
           {}\n\
           [ Число: {status} ]\n\
         ━━━━━━━━━━━━━━━━━━━━\n\
         🎯 Ставка: <b>{bet}</b> на <b>{guess}</b>\n\
         ✨ <i>Шарик в пути...</i>",
        wheel.join(" ")
    )
}

// ───────────────────────── /dice ─────────────────────────
pub async fn cmd_dice(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Some(bet_str) = raw_args.split_whitespace().next() else {
        let _ = bot
            .send_html(chat_id, "Укажите ставку: <code>/dice 100</code>")
            .await;
        return;
    };
    let Ok(bet) = bet_str.parse::<i64>() else {
        let _ = bot
            .send_html(chat_id, "Ставка должна быть числом от 100 до 50,000,000 сыроежек.")
            .await;
        return;
    };
    if !(100..=50_000_000).contains(&bet) {
        let _ = bot
            .send_html(chat_id, "Ставка должна быть числом от 100 до 50,000,000 сыроежек.")
            .await;
        return;
    }

    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user.id, None, None)
        .await
    else {
        return;
    };
    let sick =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user.id, Some(&data))
            .await;
    if sick.iter().any(|d| d == "gonorrhea") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Гонорея</b>: Крупье брезгует пускать тебя за стол. Игра запрещена!",
            )
            .await;
        return;
    }

    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if (balance as i128) - (bet as i128) < -5000 {
        let _ = bot
            .send_html(chat_id, "Ваш кредитный лимит (-5000) исчерпан. Пополните баланс.")
            .await;
        return;
    }

    ask_casino_confirmation(bot, message, "dice", bet, None).await;
}

pub async fn cb_dice_confirm(state: &AppState, bot: &Arc<BotClient>, cb: &CallbackQuery) {
    let cb_data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = cb_data.split('_').collect();
    let Some(bet) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) else {
        return;
    };
    if !(100..=50_000_000).contains(&bet) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Некорректная ставка."), true)
            .await;
        return;
    }
    let owner_id = parts.get(4).and_then(|s| s.parse::<i64>().ok());
    if owner_id.is_some_and(|oid| cb.from.id != oid) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Это не ваша игра!"), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let message_id = msg.message_id;

    if !state.confirm_locks.try_acquire(chat_id, message_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ваша ставка уже обрабатывается..."), true)
            .await;
        return;
    }

    let res = state
        .user_mgr
        .update_user_balance(chat_id, user_id, -bet, Some(-5000))
        .await;
    if !matches!(res, Ok(Some(_))) {
        state.confirm_locks.release(chat_id, message_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств!"), true)
            .await;
        return;
    }

    let _ = bot.delete_message(chat_id, message_id).await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;

    let is_creator = user_id == state.config.creator_id;
    let (player_roll, bot_roll) = {
        let mut rng = rand::thread_rng();
        let forced_win = is_creator || rng.gen_range(1..=100) <= 35;
        loop {
            let p = rng.gen_range(1..=6);
            let b = rng.gen_range(1..=6);
            if forced_win && p > b {
                break (p, b);
            }
            if !forced_win && b > p {
                break (p, b);
            }
        }
    };

    let mut text = format!(
        "🎲 <b>Игра в кости</b>\n\nВы бросили: <b>{player_roll}</b>\nБот бросил: <b>{bot_roll}</b>\n\n"
    );
    if player_roll > bot_roll {
        let profit = bet;
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, bet + profit, None)
            .await;
        text.push_str(&format!("🎉 Вы победили! Выиграно: <b>{profit}</b> сыроежек."));
    } else if player_roll < bot_roll {
        text.push_str(&format!("❌ Вы проиграли <b>{bet}</b> сыроежек."));
    } else {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, bet, None)
            .await;
        text.push_str("🤝 Ничья! Ставка возвращена.");
    }

    if let Ok(sent) = bot.send_html(chat_id, text).await {
        schedule_delete(Arc::clone(bot), chat_id, vec![sent.message_id, message_id], 40);
    }
    state.confirm_locks.release(chat_id, message_id);
}

// ───────────────────────── /slots ─────────────────────────
pub async fn cmd_slots(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());

    if check_maintenance(&state.db, &state.cache).await && user_id != state.config.creator_id {
        let _ = bot
            .send_html(
                chat_id,
                "🛠 <b>Бот на техническом обслуживании.</b>\nИгровые команды временно отключены.",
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
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot.send_html(chat_id, "🚫").await;
        return;
    }

    let sick =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data))
            .await;
    if sick.iter().any(|d| d == "gonorrhea") {
        let _ = bot.send_html(chat_id, "🦠 Крупье брезгует вами.").await;
        return;
    }

    let Some(bet_str) = raw_args.split_whitespace().next() else {
        let _ = bot
            .send_html(chat_id, "Укажите ставку: <code>/slots 100</code>")
            .await;
        return;
    };
    let Ok(bet) = bet_str.parse::<i64>() else {
        let _ = bot.send_html(chat_id, "Числом!").await;
        return;
    };
    if !(10..=50_000_000).contains(&bet) {
        let _ = bot
            .send_html(chat_id, "Ставка должна быть от 10 до 50 000 000.")
            .await;
        return;
    }
    if (data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) as i128) - (bet as i128) < -5000 {
        let _ = bot.send_html(chat_id, "Кредит!").await;
        return;
    }

    ask_casino_confirmation(bot, message, "slots", bet, None).await;
}

pub async fn cb_slots_confirm(state: &AppState, bot: &Arc<BotClient>, cb: &CallbackQuery) {
    let cb_data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = cb_data.split('_').collect();
    let Some(bet) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) else {
        return;
    };
    if !(10..=50_000_000).contains(&bet) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Некорректная ставка."), true)
            .await;
        return;
    }
    let owner_id = parts.get(4).and_then(|s| s.parse::<i64>().ok());
    if owner_id.is_some_and(|oid| cb.from.id != oid) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Это не ваша игра!"), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let message_id = msg.message_id;

    if !state.confirm_locks.try_acquire(chat_id, message_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ваша ставка уже обрабатывается..."), true)
            .await;
        return;
    }

    let full_name = escape_html(&cb.from.full_name());
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    else {
        state.confirm_locks.release(chat_id, message_id);
        return;
    };

    let debited = state
        .user_mgr
        .update_user_balance(chat_id, user_id, -bet, Some(-5000))
        .await;
    if !matches!(debited, Ok(Some(_))) {
        state.confirm_locks.release(chat_id, message_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств!"), true)
            .await;
        return;
    }

    let _ = bot.delete_message(chat_id, message_id).await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;

    let casino_title =
        get_season_string(&state.db, &state.cache, "bj_start", "КАЗИНО ЗАКУЛИСЬЕ").await;

    let Ok(sent) = bot
        .send_html(
            chat_id,
            slots_frame(["❓", "❓", "❓"], "Подготовка...", bet, &casino_title),
        )
        .await
    else {
        let _ = state.user_mgr.update_user_balance(chat_id, user_id, bet, None).await;
        state.confirm_locks.release(chat_id, message_id);
        return;
    };

    for status in ["▓░░░░", "▓▓▓░░", "▓▓▓▓▓"] {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let frame_slots = {
            let mut rng = rand::thread_rng();
            let mut s = [
                *SLOTS_EMOJIS.choose(&mut rng).unwrap(),
                *SLOTS_EMOJIS.choose(&mut rng).unwrap(),
                *SLOTS_EMOJIS.choose(&mut rng).unwrap(),
            ];
            if rng.gen::<f64>() < 0.15 {
                let glitches = ["ζ", "⧫", "☠", "⌬", "╳"];
                let idx = rng.gen_range(0..3);
                s[idx] = *glitches.choose(&mut rng).unwrap();
            }
            s
        };
        if bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                sent.message_id,
                slots_frame(frame_slots, &format!("Вращение: {status}"), bet, &casino_title),
            ))
            .await
            .is_err()
        {
            break;
        }
    }

    let target_chance = state
        .chances
        .get_user_win_chance(
            &state.config,
            &state.db,
            &state.cache,
            &state.user_mgr,
            chat_id,
            user_id,
            "slots",
            35,
        )
        .await;
    let is_creator = user_id == state.config.creator_id;

    let final_slots = {
        let mut rng = rand::thread_rng();
        let forced_win = is_creator || rng.gen_range(1..=100) <= target_chance;
        if forced_win {
            if is_creator || rng.gen_range(1..=100) <= 15 {
                if is_creator {
                    ["7️⃣", "7️⃣", "7️⃣"]
                } else {
                    match *["jackpot", "mega", "three"].choose(&mut rng).unwrap() {
                        "jackpot" => ["7️⃣", "7️⃣", "7️⃣"],
                        "mega" => {
                            let sym = *["💎", "🔔"].choose(&mut rng).unwrap();
                            [sym, sym, sym]
                        }
                        _ => {
                            let sym = *["🍒", "🍋", "🍉", "🍇"].choose(&mut rng).unwrap();
                            [sym, sym, sym]
                        }
                    }
                }
            } else {
                loop {
                    let s = [
                        *SLOTS_EMOJIS.choose(&mut rng).unwrap(),
                        *SLOTS_EMOJIS.choose(&mut rng).unwrap(),
                        *SLOTS_EMOJIS.choose(&mut rng).unwrap(),
                    ];
                    let has_pair = s[0] == s[1] || s[1] == s[2] || s[0] == s[2];
                    let all_eq = s[0] == s[1] && s[1] == s[2];
                    if has_pair && !all_eq {
                        break s;
                    }
                }
            }
        } else {
            loop {
                let s = [
                    *SLOTS_EMOJIS.choose(&mut rng).unwrap(),
                    *SLOTS_EMOJIS.choose(&mut rng).unwrap(),
                    *SLOTS_EMOJIS.choose(&mut rng).unwrap(),
                ];
                if s[0] != s[1] && s[1] != s[2] && s[0] != s[2] {
                    break s;
                }
            }
        }
    };

    let mut profit = 0_i64;
    let status = if final_slots[0] == final_slots[1] && final_slots[1] == final_slots[2] {
        let (p, mult) = if final_slots[0] == "7️⃣" {
            (bet * 20, "JACKPOT x20! 🏆")
        } else if final_slots[0] == "💎" || final_slots[0] == "🔔" {
            (bet * 10, "MEGA x10! 💎")
        } else {
            (bet * 5, "WIN x5! 🍒")
        };
        profit = p;
        format!("🎉 <b>ПОБЕДА!</b>\n  +{profit} сыр. | {mult}")
    } else if final_slots[0] == final_slots[1]
        || final_slots[1] == final_slots[2]
        || final_slots[0] == final_slots[2]
    {
        let pair = if final_slots[0] == final_slots[1] || final_slots[0] == final_slots[2] {
            final_slots[0]
        } else {
            final_slots[1]
        };
        let (p, mult) = if pair == "7️⃣" {
            (bet * 2, "PAIRS x2!")
        } else if pair == "💎" || pair == "🔔" {
            ((bet as f64 * 1.5) as i64, "PAIRS x1.5!")
        } else {
            ((bet as f64 * 0.5) as i64, "PAIRS x0.5!")
        };
        profit = p;
        if profit > 0 {
            format!("🎉 <b>ПОБЕДА!</b>\n  +{profit} сыр. | {mult}")
        } else {
            format!("💀 <b>ПРОИГРЫШ</b>\n  -{bet} сыр.")
        }
    } else {
        format!("💀 <b>ПРОИГРЫШ</b>\n  -{bet} сыр.")
    };

    if profit > 0 {
        if data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) {
            profit += (profit as f64 * 0.1) as i64;
        }
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, bet + profit, None)
            .await;
    }

    let final_text = get_glitch_text(
        &state.db,
        &state.cache,
        &slots_frame(final_slots, &status, bet, &casino_title),
    )
    .await;
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, sent.message_id, final_text))
        .await;
    schedule_delete(Arc::clone(bot), chat_id, vec![sent.message_id, message_id], 40);
    state.confirm_locks.release(chat_id, message_id);
}

// ───────────────────────── /roulette ─────────────────────────
pub async fn cmd_roulette(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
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
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot.send_html(chat_id, "🚫").await;
        return;
    }
    let sick =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data))
            .await;
    if sick.iter().any(|d| d == "gonorrhea") {
        let _ = bot.send_html(chat_id, "🦠").await;
        return;
    }

    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if args.len() < 2 {
        let _ = bot
            .send_html(chat_id, "Использование: <code>/roulette [ставка] [1-36]</code>")
            .await;
        return;
    }
    let (Ok(bet), Ok(guess)) = (args[0].parse::<i64>(), args[1].parse::<i64>()) else {
        let _ = bot.send_html(chat_id, "Нужны числа.").await;
        return;
    };
    if !(100..=50_000_000).contains(&bet) || !(1..=36).contains(&guess) {
        let _ = bot.send_html(chat_id, "Ошибка параметров.").await;
        return;
    }
    if (data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) as i128) - (bet as i128) < -5000 {
        let _ = bot.send_html(chat_id, "Лимит!").await;
        return;
    }

    ask_casino_confirmation(bot, message, "roulette", bet, Some(&guess.to_string())).await;
}

pub async fn cb_roulette_confirm(state: &AppState, bot: &Arc<BotClient>, cb: &CallbackQuery) {
    let cb_data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = cb_data.split('_').collect();
    let Some(bet) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) else {
        return;
    };
    let Some(owner_id) = parts.get(4).and_then(|s| s.parse::<i64>().ok()) else {
        return;
    };
    let Some(guess) = parts.get(5).and_then(|s| s.parse::<i64>().ok()) else {
        return;
    };
    if !(100..=50_000_000).contains(&bet) || !(1..=36).contains(&guess) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Некорректные параметры ставки."), true)
            .await;
        return;
    }
    if cb.from.id != owner_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Это не ваша игра!"), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let message_id = msg.message_id;

    if !state.confirm_locks.try_acquire(chat_id, message_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ваша ставка уже обрабатывается..."), true)
            .await;
        return;
    }

    let full_name = escape_html(&cb.from.full_name());
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    else {
        state.confirm_locks.release(chat_id, message_id);
        return;
    };
    let debited = state
        .user_mgr
        .update_user_balance(chat_id, user_id, -bet, Some(-5000))
        .await;
    if !matches!(debited, Ok(Some(_))) {
        state.confirm_locks.release(chat_id, message_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств!"), true)
            .await;
        return;
    }

    let _ = bot.delete_message(chat_id, message_id).await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;

    let title = get_season_string(&state.db, &state.cache, "roulette_start", "ВИХРЬ СУДЬБЫ").await;
    let Ok(sent) = bot
        .send_html(chat_id, roulette_frame(-1, "??", bet, &title, guess))
        .await
    else {
        let _ = state.user_mgr.update_user_balance(chat_id, user_id, bet, None).await;
        state.confirm_locks.release(chat_id, message_id);
        return;
    };

    for i in 0..4_isize {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let num = rand::thread_rng().gen_range(1..=36);
        if bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                sent.message_id,
                roulette_frame(i * 2, &num.to_string(), bet, &title, guess),
            ))
            .await
            .is_err()
        {
            break;
        }
    }

    let chance = state
        .chances
        .get_user_win_chance(
            &state.config,
            &state.db,
            &state.cache,
            &state.user_mgr,
            chat_id,
            user_id,
            "roulette",
            -1,
        )
        .await;
    let is_creator = user_id == state.config.creator_id;
    let result_number = {
        let mut rng = rand::thread_rng();
        if is_creator {
            guess
        } else if chance != -1 {
            if rng.gen_range(1..=100) <= chance {
                let offset = *[-1, 0, 1].choose(&mut rng).unwrap();
                (guess + offset).clamp(1, 36)
            } else {
                let mut r = rng.gen_range(1..=36);
                let mut attempts = 0;
                while (r - guess).abs() <= 4 && attempts < 50 {
                    r = rng.gen_range(1..=36);
                    attempts += 1;
                }
                r
            }
        } else {
            rng.gen_range(1..=36)
        }
    };

    let diff = (result_number - guess).abs();
    let (total_win, mult_text) = if diff == 0 {
        (bet * 3, "ТОЧНО! x3 🎯")
    } else if diff <= 2 {
        ((bet as f64 * 1.5) as i64, "РЯДОМ! x1.5 ✨")
    } else if diff <= 4 {
        ((bet as f64 * 1.1) as i64, "БЛИЗКО! x1.1 🔹")
    } else {
        (0, "МИМО 💨")
    };

    let res_text = if total_win > 0 {
        let mut profit = total_win - bet;
        if data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) {
            profit += (profit as f64 * 0.1) as i64;
        }
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, bet + profit, None)
            .await;
        format!("✅ <b>ВЫИГРЫШ: +{profit}</b>\n{mult_text}")
    } else {
        format!("❌ <b>ПРОИГРЫШ: -{bet}</b>\n{mult_text}")
    };

    let raw_final = format!(
        "🌀 <b>{title}</b> 🌀\n\
         ━━━━━━━━━━━━━━━━━━━━\n\
           🌟 🌟 🌟 🌟 🌟 🌟 🌟 🌟\n\
           [ ВЫПАЛО: <b>{result_number}</b> ]\n\
         ━━━━━━━━━━━━━━━━━━━━\n\
         {res_text}"
    );
    let final_text = get_glitch_text(&state.db, &state.cache, &raw_final).await;
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, sent.message_id, final_text))
        .await;
    schedule_delete(Arc::clone(bot), chat_id, vec![sent.message_id, message_id], 40);
    state.confirm_locks.release(chat_id, message_id);
}
