use std::sync::Arc;
use std::time::Duration;

use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder,
    InlineKeyboardMarkup, Message, SendMessageParams,
};
use rand::Rng;
use tokio::sync::Mutex;

use crate::escape::escape_html;
use crate::prestige::get_prestige_perks;
use crate::state::{AppState, JackpotLobby, JackpotPlayer};
use crate::utils::format_spaces;

pub fn calculate_jackpot_tickets(players: &[JackpotPlayer]) -> (Vec<(JackpotPlayer, i64, i64)>, i64) {
    let mut ranges = Vec::with_capacity(players.len());
    let mut cur = 1_i64;
    for p in players {
        let weight = ((p.bet as f64) * (1.0 + (p.luck_bonus as f64 / 100.0))) as i64;
        let w = weight.max(1);
        let start_t = cur;
        let end_t = cur.saturating_add(w - 1);
        ranges.push((p.clone(), start_t, end_t));
        cur = end_t.saturating_add(1);
    }
    (ranges, cur.saturating_sub(1))
}

pub fn pick_jackpot_winner<'a>(
    ranges: &'a [(JackpotPlayer, i64, i64)],
    total_tickets: i64,
) -> Option<&'a JackpotPlayer> {
    if ranges.is_empty() || total_tickets <= 0 {
        return None;
    }
    let winning_ticket = {
        let mut rng = rand::thread_rng();
        rng.gen_range(1..=total_tickets)
    };
    for (p, start_t, end_t) in ranges {
        if winning_ticket >= *start_t && winning_ticket <= *end_t {
            return Some(p);
        }
    }
    ranges.last().map(|(p, _, _)| p)
}

fn chat_lock(state: &AppState, chat_id: i64) -> Arc<Mutex<()>> {
    state
        .jackpot_locks
        .entry(chat_id)
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn build_jackpot_kb(chat_id: i64, min_bet: i64) -> InlineKeyboardMarkup {
    let b1 = min_bet.max(100);
    let b2 = b1.saturating_mul(5);
    let b3 = b1.saturating_mul(25);
    let b4 = b1.saturating_mul(100);
    InlineKeyboardBuilder::new()
        .button(format!("+{}", format_spaces(b1)), format!("jp_bet_{chat_id}_{b1}"))
        .button(format!("+{}", format_spaces(b2)), format!("jp_bet_{chat_id}_{b2}"))
        .button(format!("+{}", format_spaces(b3)), format!("jp_bet_{chat_id}_{b3}"))
        .button(format!("+{}", format_spaces(b4)), format!("jp_bet_{chat_id}_{b4}"))
        .button("💰 All-in", format!("jp_allin_{chat_id}"))
        .button("🎲 Крутить барабан", format!("jp_roll_{chat_id}"))
        .button("❌ Отменить", format!("jp_cancel_{chat_id}"))
        .adjust_rows(&[2, 2, 1, 1, 1])
        .as_markup()
}

fn render_jackpot_lobby_text(lobby: &JackpotLobby) -> String {
    let total_pot: i64 = lobby.players.iter().map(|p| p.bet).sum();
    let rem_sec = (lobby.expires - now_secs()).max(0.0) as i64;
    let (ranges, total_tickets) = calculate_jackpot_tickets(&lobby.players);

    let players_text = if lobby.players.is_empty() {
        "<i>Пока никто не сделал ставку. Будьте первым!</i>\n".to_string()
    } else {
        let mut s = String::new();
        for (i, (p, start_t, end_t)) in ranges.iter().enumerate() {
            let luck_badge = if p.luck_bonus > 0 {
                format!(" [+{}% 🍀]", p.luck_bonus)
            } else {
                String::new()
            };
            let cnt = end_t - start_t + 1;
            let pct = if total_tickets > 0 {
                (cnt as f64 / total_tickets as f64) * 100.0
            } else {
                0.0
            };
            s.push_str(&format!(
                "{}. <b>{}</b>: {} сыр. ({pct:.1}%){luck_badge}\n",
                i + 1,
                escape_html(&p.name),
                format_spaces(p.bet)
            ));
        }
        s
    };

    format!(
        "🎰 <b>ДЖЕКПОТ (ОБЩИЙ БАНК)</b> 🎰\n\
         ━━━━━━━━━━━━━━━━━━━━━━\n\
         💰 Банк: <b>{}</b> сыроежек\n\
         👥 Участников: <b>{}</b>\n\
         🪙 Минимальная ставка: <b>{}</b> сыр.\n\
         ⏳ До авто-ролла: <b>{rem_sec}</b> сек.\n\n\
         📊 <b>Участники и шансы:</b>\n\
         {players_text}\n\
         💡 <i>Чем больше ваш вклад, тем выше шанс сорвать весь банк! Перк удачи Престижа дает дополнительные билеты.</i>",
        format_spaces(total_pot),
        lobby.players.len(),
        format_spaces(lobby.min_bet)
    )
}

async fn safe_refund_jackpot(state: &AppState, chat_id: i64) -> bool {
    let lock = chat_lock(state, chat_id);
    let _guard = lock.lock().await;
    let Some((_, lobby)) = state
        .active_jackpots
        .remove_if(&chat_id, |_, l| l.state == "lobby")
    else {
        return false;
    };
    for p in lobby.players {
        if p.bet > 0 {
            let _ = state
                .user_mgr
                .update_user_balance(chat_id, p.id, p.bet, None)
                .await;
        }
    }
    true
}

fn spawn_timer_loop(state: Arc<AppState>, chat_id: i64, message_id: i64) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let status = state.active_jackpots.get(&chat_id).map(|l| {
                (
                    l.state.clone(),
                    l.expires,
                    l.players.len(),
                    l.message_id == Some(message_id),
                )
            });
            let Some((st, expires, players_len, same_msg)) = status else {
                break;
            };
            if st != "lobby" || !same_msg {
                break;
            }
            if now_secs() >= expires {
                if players_len >= 2 {
                    run_jackpot_drawing(Arc::clone(&state), chat_id, message_id).await;
                } else {
                    safe_refund_jackpot(&state, chat_id).await;
                    let _ = state
                        .bot
                        .edit_message_text(EditMessageTextParams::new(
                            chat_id,
                            message_id,
                            "⏱ <b>Время вышло!</b> В джекпоте не набралось минимум 2 участника. Все ставки возвращены.",
                        ))
                        .await;
                }
                break;
            }
        }
    });
}

async fn run_jackpot_drawing(state: Arc<AppState>, chat_id: i64, message_id: i64) {
    let (players, total_pot, ranges, total_tickets, winner) = {
        let lock = chat_lock(&state, chat_id);
        let _guard = lock.lock().await;
        let Some(mut lobby_ref) = state.active_jackpots.get_mut(&chat_id) else {
            return;
        };
        if lobby_ref.state != "lobby" {
            return;
        }
        lobby_ref.state = "rolling".to_string();
        let players = lobby_ref.players.clone();
        drop(lobby_ref);
        state.active_jackpots.remove(&chat_id);

        if players.len() < 2 {
            for p in &players {
                if p.bet > 0 {
                    let _ = state
                        .user_mgr
                        .update_user_balance(chat_id, p.id, p.bet, None)
                        .await;
                }
            }
            let _ = state
                .bot
                .edit_message_text(EditMessageTextParams::new(
                    chat_id,
                    message_id,
                    "❌ Для запуска джекпота необходимо минимум 2 игрока! Ставки возвращены.",
                ))
                .await;
            return;
        }

        let total_pot: i64 = players.iter().map(|p| p.bet).sum();
        let (ranges, total_tickets) = calculate_jackpot_tickets(&players);
        let Some(w) = pick_jackpot_winner(&ranges, total_tickets).cloned() else {
            return;
        };
        (players, total_pot, ranges, total_tickets, w)
    };

    let frames = [
        ("Запускаем колесо фортуны...", "🌀 [ ░ ░ ░ ░ ░ ░ ░ ░ ░ ░ ]"),
        ("Барабан набирает обороты...", "🌀 [ █ █ █ █ █ ░ ░ ░ ░ ░ ]"),
        ("Колесо замедляется... Выбираем счастливчика...", "🌀 [ █ █ █ █ █ █ █ █ █ █ ]"),
    ];
    for (subtitle, bar) in frames {
        let txt = format!(
            "🎰 <b>СТАВКИ ЗАКРЫТЫ!</b>\n\
             💰 Общий банк: <b>{}</b> сыроежек!\n\n\
             🎲 <i>{subtitle}</i>\n\
             {bar}",
            format_spaces(total_pot)
        );
        let _ = state
            .bot
            .edit_message_text(EditMessageTextParams::new(chat_id, message_id, txt))
            .await;
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    let _ = state
        .user_mgr
        .update_user_balance(chat_id, winner.id, total_pot, None)
        .await;

    let winner_tickets = ranges
        .iter()
        .find(|(p, _, _)| p.id == winner.id)
        .map(|(_, s, e)| e - s + 1)
        .unwrap_or(0);
    let winner_pct = if total_tickets > 0 {
        (winner_tickets as f64 / total_tickets as f64) * 100.0
    } else {
        0.0
    };

    let result_text = format!(
        "👑 <b>ДЖЕКПОТ СОРВАН! ПОЗДРАВЛЯЕМ!</b> 👑\n\
         ━━━━━━━━━━━━━━━━━━━━━━\n\
         🏆 Победитель: <b>{}</b>\n\
         💰 Выигрыш: <b>+{}</b> сыроежек!\n\
         🎯 Шанс на победу: <b>{winner_pct:.1}%</b> (вклад: {} сыр.)\n\
         👥 Всего участников: <b>{}</b>\n\n\
         🎉 <i>Все средства из общего банка успешно переведены на баланс победителя!</i>",
        escape_html(&winner.name),
        format_spaces(total_pot),
        format_spaces(winner.bet),
        players.len()
    );

    let kb = InlineKeyboardBuilder::new()
        .button("🔥 Сыграть ещё раз", format!("jp_new_{chat_id}"))
        .as_markup();
    if state
        .bot
        .edit_message_text(
            EditMessageTextParams::new(chat_id, message_id, &result_text).markup(Some(kb.clone())),
        )
        .await
        .is_err()
    {
        let _ = state
            .bot
            .send_message(SendMessageParams::new(chat_id, result_text).markup(Some(kb)))
            .await;
    }
}

pub async fn cmd_jackpot(state: &Arc<AppState>, bot: &BotClient, message: &Message, args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = user.full_name();

    if !message.chat.is_group() {
        let _ = bot
            .send_html(chat_id, "❌ Игра в Джекпот доступна только в групповых чатах!")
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
        let _ = bot.send_html(chat_id, "🚫 Вы заблокированы.").await;
        return;
    }

    let min_bet = args
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|&v| v > 0)
        .map(|v| v.min(100_000_000_000))
        .unwrap_or(1000);

    let lock = chat_lock(state, chat_id);
    let _guard = lock.lock().await;
    if let Some(existing) = state.active_jackpots.get(&chat_id) {
        let text = render_jackpot_lobby_text(&existing);
        let kb = build_jackpot_kb(chat_id, existing.min_bet);
        let _ = bot
            .send_message(
                SendMessageParams::new(
                    chat_id,
                    format!("⚠️ В этом чате уже запущена игра!\n\n{text}"),
                )
                .markup(Some(kb)),
            )
            .await;
        return;
    }

    let lobby = JackpotLobby {
        chat_id,
        host_id: user_id,
        min_bet,
        state: "lobby".to_string(),
        players: Vec::new(),
        expires: now_secs() + 60.0,
        message_id: None,
    };
    let text = render_jackpot_lobby_text(&lobby);
    let kb = build_jackpot_kb(chat_id, min_bet);
    state.active_jackpots.insert(chat_id, lobby);
    drop(_guard);

    if let Ok(sent) = bot
        .send_message(SendMessageParams::new(chat_id, text).markup(Some(kb)))
        .await
    {
        if let Some(mut entry) = state.active_jackpots.get_mut(&chat_id) {
            entry.message_id = Some(sent.message_id);
        }
        spawn_timer_loop(Arc::clone(state), chat_id, sent.message_id);
    }
}

async fn handle_jackpot_deposit(
    state: &AppState,
    bot: &BotClient,
    cb: &CallbackQuery,
    chat_id: i64,
    amount: i64,
) {
    if amount <= 0 {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Сумма должна быть больше нуля."), true)
            .await;
        return;
    }
    let user_id = cb.from.id;
    let full_name = cb.from.full_name();
    let Some(msg) = &cb.message else { return };

    let lock = chat_lock(state, chat_id);
    let _guard = lock.lock().await;

    let current_pot: Option<i64> = state.active_jackpots.get(&chat_id).and_then(|lobby_ref| {
        if lobby_ref.state != "lobby" {
            None
        } else {
            Some(lobby_ref.players.iter().fold(0_i64, |acc, p| acc.saturating_add(p.bet)))
        }
    });
    let Some(pot_before) = current_pot else {
        drop(_guard);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Игра уже завершена или не активна."), true)
            .await;
        return;
    };
    if pot_before.checked_add(amount).is_none() {
        drop(_guard);
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Банк игры достиг максимального лимита."), true)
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
        drop(_guard);
        let _ = bot
            .answer_callback_query(&cb.id, Some("🚫 Вы заблокированы."), true)
            .await;
        return;
    }
    let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if bal < amount {
        drop(_guard);
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some(&format!(
                    "💸 Недостаточно сыроежек! Ваш баланс: {} сыр.",
                    format_spaces(bal)
                )),
                true,
            )
            .await;
        return;
    }

    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, user_id, -amount, Some(0))
            .await,
        Ok(Some(_))
    ) {
        return;
    }

    let (text, kb) = {
        let Some(mut lobby_ref) = state.active_jackpots.get_mut(&chat_id) else {
            return;
        };
        let luck_bonus = get_prestige_perks(&data).luck_bonus;
        if let Some(existing) = lobby_ref.players.iter_mut().find(|p| p.id == user_id) {
            existing.bet = existing.bet.saturating_add(amount);
            existing.luck_bonus = luck_bonus;
            existing.name = full_name;
        } else {
            lobby_ref.players.push(JackpotPlayer {
                id: user_id,
                name: full_name,
                bet: amount,
                luck_bonus,
            });
        }
        let now = now_secs();
        lobby_ref.expires = (now + 120.0).min(lobby_ref.expires.max(now + 30.0));
        (
            render_jackpot_lobby_text(&lobby_ref),
            build_jackpot_kb(chat_id, lobby_ref.min_bet),
        )
    };
    drop(_guard);

    let _ = bot
        .answer_callback_query(
            &cb.id,
            Some(&format!("✅ Ставка {} сыр. принята!", format_spaces(amount))),
            false,
        )
        .await;
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(kb)))
        .await;
}

pub async fn cb_jp_bet(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let parts: Vec<&str> = cb.data.as_deref().unwrap_or("").split('_').collect();
    if parts.len() < 4 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let (Ok(chat_id), Ok(amount)) = (parts[2].parse::<i64>(), parts[3].parse::<i64>()) else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    handle_jackpot_deposit(state, bot, cb, chat_id, amount).await;
}

pub async fn cb_jp_allin(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let parts: Vec<&str> = cb.data.as_deref().unwrap_or("").split('_').collect();
    let Some(chat_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    let full_name = cb.from.full_name();
    let bal = state
        .user_mgr
        .get_user_data(
            chat_id,
            cb.from.id,
            Some(&full_name),
            cb.from.username.as_deref(),
        )
        .await
        .ok()
        .and_then(|d| d.get("balance").and_then(|v| v.as_i64()))
        .unwrap_or(0);
    if bal <= 0 {
        let _ = bot
            .answer_callback_query(&cb.id, Some("💸 У вас нет сыроежек для ставки!"), true)
            .await;
        return;
    }
    handle_jackpot_deposit(state, bot, cb, chat_id, bal).await;
}

pub async fn cb_jp_roll(state: &Arc<AppState>, bot: &BotClient, cb: &CallbackQuery) {
    let parts: Vec<&str> = cb.data.as_deref().unwrap_or("").split('_').collect();
    let Some(chat_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    let Some(msg) = &cb.message else { return };
    let user_id = cb.from.id;

    let check = state.active_jackpots.get(&chat_id).map(|l| {
        (
            l.state.clone(),
            l.players.len(),
            l.host_id,
            l.players.iter().any(|p| p.id == user_id),
        )
    });
    let Some((st, players_len, host_id, is_participant)) = check else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Игра уже не активна."), true)
            .await;
        return;
    };
    if st != "lobby" {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Игра уже не активна."), true)
            .await;
        return;
    }
    if players_len < 2 {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Для запуска нужно минимум 2 участника!"), true)
            .await;
        return;
    }
    if user_id != host_id && !is_participant {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Вы не являетесь участником этой игры!"), true)
            .await;
        return;
    }

    let _ = bot
        .answer_callback_query(&cb.id, Some("🎲 Запускаем колесо фортуны!"), false)
        .await;
    run_jackpot_drawing(Arc::clone(state), chat_id, msg.message_id).await;
}

pub async fn cb_jp_cancel(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let parts: Vec<&str> = cb.data.as_deref().unwrap_or("").split('_').collect();
    let Some(chat_id) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    let user_id = cb.from.id;
    let Some(host_id) = state.active_jackpots.get(&chat_id).map(|l| l.host_id) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Игра уже завершена."), false)
            .await;
        return;
    };
    if user_id != host_id && !state.config.creator_ids.contains(&user_id) {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("⛔ Только создатель игры может её отменить!"),
                true,
            )
            .await;
        return;
    }
    safe_refund_jackpot(state, chat_id).await;
    let _ = bot
        .answer_callback_query(
            &cb.id,
            Some("❌ Игра отменена. Все ставки возвращены."),
            false,
        )
        .await;
    if let Some(msg) = &cb.message {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ <b>Джекпот отменён создателем.</b> Все сделанные ставки возвращены участникам.",
            ))
            .await;
    }
}

pub async fn cb_jp_new(state: &Arc<AppState>, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let msg_id = msg.message_id;

    if let Ok(u) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await {
        if u.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
            let _ = bot.answer_callback_query(&cb.id, Some("🚫 Вы заблокированы."), true).await;
            return;
        }
    }

    let lock = chat_lock(state, chat_id);
    let _guard = lock.lock().await;
    if state.active_jackpots.contains_key(&chat_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Игра уже запущена!"), true)
            .await;
        return;
    }
    let lobby = JackpotLobby {
        chat_id,
        host_id: user_id,
        min_bet: 1000,
        state: "lobby".to_string(),
        players: Vec::new(),
        expires: now_secs() + 60.0,
        message_id: Some(msg_id),
    };
    let text = render_jackpot_lobby_text(&lobby);
    let kb = build_jackpot_kb(chat_id, 1000);
    state.active_jackpots.insert(chat_id, lobby);
    drop(_guard);

    let _ = bot.answer_callback_query(&cb.id, None, false).await;
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg_id, text).markup(Some(kb)))
        .await;
    spawn_timer_loop(Arc::clone(state), chat_id, msg_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jackpot_tickets_and_winner() {
        let players = vec![
            JackpotPlayer {
                id: 1,
                name: "Alice".into(),
                bet: 1000,
                luck_bonus: 50,
            },
            JackpotPlayer {
                id: 2,
                name: "Bob".into(),
                bet: 1000,
                luck_bonus: 0,
            },
        ];
        let (ranges, total) = calculate_jackpot_tickets(&players);
        assert_eq!(ranges[0].1, 1);
        assert_eq!(ranges[0].2, 1500);
        assert_eq!(ranges[1].1, 1501);
        assert_eq!(ranges[1].2, 2500);
        assert_eq!(total, 2500);
        assert!(pick_jackpot_winner(&ranges, total).is_some());
    }
}
