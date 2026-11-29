use std::sync::Arc;
use std::time::Duration;

use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageReplyMarkupParams, EditMessageTextParams,
    InlineKeyboardBuilder, InlineKeyboardMarkup, Message, SendMessageParams,
};

use crate::escape::escape_html;
use crate::state::{AppState, DiceDuelSession};
use crate::utils::format_spaces;

fn mention(user_id: i64, name: &str) -> String {
    let safe = if name.trim().is_empty() {
        "Игрок"
    } else {
        name
    };
    format!(
        "<a href=\"tg://user?id={user_id}\">{}</a>",
        escape_html(safe)
    )
}

fn accept_keyboard(challenger_id: i64) -> InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button("⚔️ Принять вызов", format!("duel_accept:{challenger_id}"))
        .button("❌ Отклонить", format!("duel_decline:{challenger_id}"))
        .adjust(2)
        .as_markup()
}

pub fn parse_duel_bet(args: &str, default_bet: i64) -> i64 {
    for token in args.split_whitespace() {
        let cleaned = token.replace([',', '_'], "");
        if cleaned.is_ascii()
            && !cleaned.is_empty()
            && cleaned.chars().all(|c| c.is_ascii_digit())
            && cleaned.len() <= 18
        {
            if let Ok(v) = cleaned.parse::<i64>() {
                if v > 0 {
                    return v;
                }
            }
        }
    }
    default_bet
}

pub fn compute_duel_pot_and_tax(bet: i64, tax_pct: f64) -> (i64, i64, i64) {
    let total_pot = bet.saturating_mul(2);
    let tax = ((total_pot as f64) * tax_pct) as i64;
    let win_prize = total_pot - tax;
    (total_pot, tax, win_prize)
}

async fn cleanup_session(state: &AppState, chat_id: i64, challenger_id: i64, target_id: i64) {
    state.active_dice_duels.remove(&(chat_id, challenger_id));
    if let Some(entry) = state.pending_dice_duels_for_target.get(&(chat_id, target_id)) {
        if *entry == (chat_id, challenger_id) {
            drop(entry);
            state
                .pending_dice_duels_for_target
                .remove(&(chat_id, target_id));
        }
    }
}

async fn refund_session(state: &AppState, s: &DiceDuelSession, _action: &str) {
    let _ = state
        .user_mgr
        .update_user_balance(s.chat_id, s.challenger_id, s.bet, None)
        .await;
    if s.target_debited {
        let _ = state
            .user_mgr
            .update_user_balance(s.chat_id, s.target_id, s.bet, None)
            .await;
    }
    cleanup_session(state, s.chat_id, s.challenger_id, s.target_id).await;
}

pub async fn cmd_duel(state: &Arc<AppState>, bot: &BotClient, message: &Message, args: &str) {
    if !message.chat.is_group() {
        let _ = bot
            .send_message(
                SendMessageParams::new(message.chat.id, "⚔️ Дуэли доступны только в групповых чатах!")
                    .reply_to(message.message_id),
            )
            .await;
        return;
    }
    let Some(challenger) = &message.from else { return };
    let chat_id = message.chat.id;

    let _lock = state.dice_duel_creation_lock.lock().await;

    let target = message
        .reply_to_message
        .as_ref()
        .and_then(|r| r.from.as_ref());
    let Some(target) = target else {
        let _ = bot
            .send_message(
                SendMessageParams::new(
                    chat_id,
                    "⚔️ <b>Как вызвать на дуэль:</b>\n\n\
                     • Ответьте на сообщение игрока командой <code>/duel 1000</code>",
                )
                .reply_to(message.message_id),
            )
            .await;
        return;
    };

    if target.id == challenger.id {
        let _ = bot
            .send_message(
                SendMessageParams::new(chat_id, "🤡 Нельзя вызвать на дуэль самого себя!")
                    .reply_to(message.message_id),
            )
            .await;
        return;
    }
    if target.is_bot {
        let _ = bot
            .send_message(
                SendMessageParams::new(chat_id, "🤖 Боты не принимают дуэльные вызовы.")
                    .reply_to(message.message_id),
            )
            .await;
        return;
    }

    let min_bet = state.config.min_duel_bet;
    let bet = parse_duel_bet(args, min_bet);
    if bet < min_bet {
        let _ = bot
            .send_message(
                SendMessageParams::new(
                    chat_id,
                    format!(
                        "⚠️ Минимальная ставка для дуэли: <b>{}</b> монет.",
                        format_spaces(min_bet)
                    ),
                )
                .reply_to(message.message_id),
            )
            .await;
        return;
    }

    let c_key = (chat_id, challenger.id);
    if state.active_dice_duels.contains_key(&c_key)
        || state.pending_dice_duels_for_target.contains_key(&c_key)
    {
        let _ = bot
            .send_message(
                SendMessageParams::new(
                    chat_id,
                    "⏳ У вас уже есть активный дуэльный вызов. Дождитесь его завершения.",
                )
                .reply_to(message.message_id),
            )
            .await;
        return;
    }
    let t_key = (chat_id, target.id);
    if state.pending_dice_duels_for_target.contains_key(&t_key)
        || state.active_dice_duels.contains_key(&t_key)
    {
        let _ = bot
            .send_message(
                SendMessageParams::new(
                    chat_id,
                    format!(
                        "⚠️ {} уже ожидает ответа в другой дуэли.",
                        mention(target.id, &target.full_name())
                    ),
                )
                .reply_to(message.message_id),
            )
            .await;
        return;
    }

    let c_name = challenger.full_name();
    let t_name = target.full_name();
    let Ok(c_data) = state
        .user_mgr
        .get_user_data(
            chat_id,
            challenger.id,
            Some(&c_name),
            challenger.username.as_deref(),
        )
        .await
    else {
        return;
    };
    let c_bal = c_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if c_bal < bet {
        let _ = bot
            .send_message(
                SendMessageParams::new(
                    chat_id,
                    format!(
                        "💸 Недостаточно монет для дуэли!\nУ вас: <b>{}</b> монет, ставка: <b>{}</b>.",
                        format_spaces(c_bal),
                        format_spaces(bet)
                    ),
                )
                .reply_to(message.message_id),
            )
            .await;
        return;
    }

    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, challenger.id, -bet, Some(0))
            .await,
        Ok(Some(_))
    ) {
        let _ = bot
            .send_message(
                SendMessageParams::new(chat_id, "❌ Ошибка списания средств. Попробуйте снова.")
                    .reply_to(message.message_id),
            )
            .await;
        return;
    }

    let timeout_secs = state.config.duel_timeout_seconds;
    let (_, _, win_prize) = compute_duel_pot_and_tax(bet, state.config.duel_tax_percent);

    let session = DiceDuelSession {
        chat_id,
        challenger_id: challenger.id,
        challenger_name: c_name.clone(),
        target_id: target.id,
        target_name: t_name.clone(),
        bet,
        message_id: None,
        created_at: now_secs(),
        state: "pending".to_string(),
        target_debited: false,
    };
    state.active_dice_duels.insert(c_key, session);
    state.pending_dice_duels_for_target.insert(t_key, c_key);

    let text = format!(
        "⚔️ <b>ДУЭЛЬНЫЙ ВЫЗОВ!</b>\n\n\
         🔴 {} вызывает {} на смертельную дуэль!\n\n\
         💰 Ставка: <b>{}</b> монет\n\
         🏆 Победитель забирает банк: <b>{}</b> монет\n\
         ⏰ Вызов действителен: <b>{timeout_secs}с</b>",
        mention(challenger.id, &c_name),
        mention(target.id, &t_name),
        format_spaces(bet),
        format_spaces(win_prize)
    );
    match bot
        .send_message(SendMessageParams::new(chat_id, text).markup(Some(accept_keyboard(challenger.id))))
        .await
    {
        Ok(sent) => {
            if let Some(mut s) = state.active_dice_duels.get_mut(&c_key) {
                s.message_id = Some(sent.message_id);
            }
            let st_t = Arc::clone(state);
            let challenger_id = challenger.id;
            let sent_id = sent.message_id;
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(timeout_secs)).await;
                if let Some((_, s)) = st_t.active_dice_duels.remove_if(&(chat_id, challenger_id), |_, cur| {
                    cur.state == "pending" && cur.message_id == Some(sent_id)
                }) {
                    refund_session(&st_t, &s, "Duel Timeout Refund").await;
                    let msg_txt = format!(
                        "⏰ <b>Время вызова истекло!</b>\n\n\
                         {} проигнорировал вызов.\n\
                         Ставка <b>{}</b> монет возвращена {}.",
                        mention(s.target_id, &s.target_name),
                        format_spaces(s.bet),
                        mention(s.challenger_id, &s.challenger_name)
                    );
                    let _ = st_t
                        .bot
                        .edit_message_text(EditMessageTextParams::new(chat_id, sent_id, msg_txt))
                        .await;
                }
            });
        }
        Err(_) => {
            if let Some((_, s)) = state.active_dice_duels.remove(&c_key) {
                refund_session(state, &s, "Duel Delivery Refund").await;
            }
        }
    }
}

pub async fn cb_duel_accept(state: &Arc<AppState>, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Некорректный вызов."), false)
            .await;
        return;
    };
    let Some(challenger_id) = cb
        .data
        .as_deref()
        .and_then(|s| s.split(':').nth(1))
        .and_then(|s| s.parse::<i64>().ok())
    else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Некорректный вызов."), false)
            .await;
        return;
    };

    let chat_id = msg.chat.id;
    let key = (chat_id, challenger_id);
    let Some(session_snap) = state.active_dice_duels.get(&key).map(|s| s.clone()) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Дуэль уже завершена."), true)
            .await;
        return;
    };

    if session_snap.state != "pending"
        || session_snap
            .message_id
            .is_some_and(|mid| mid != msg.message_id)
    {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Этот вызов больше не активен."), true)
            .await;
        return;
    }

    if cb.from.id != session_snap.target_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("🚫 Этот вызов брошен не вам!"), true)
            .await;
        return;
    }

    if now_secs() - session_snap.created_at > state.config.duel_timeout_seconds as f64 {
        if let Some((_, s)) = state
            .active_dice_duels
            .remove_if(&key, |_, cur| cur.state == "pending")
        {
            refund_session(state, &s, "Duel Expired Refund").await;
        }
        let _ = bot
            .answer_callback_query(&cb.id, Some("⏰ Время вызова истекло."), true)
            .await;
        return;
    }

    let Ok(t_data) = state
        .user_mgr
        .get_user_data(
            chat_id,
            session_snap.target_id,
            Some(&session_snap.target_name),
            cb.from.username.as_deref(),
        )
        .await
    else {
        return;
    };
    if t_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("🚫 Вы заблокированы."), true)
            .await;
        return;
    }
    let t_bal = t_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if t_bal < session_snap.bet {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some(&format!(
                    "💸 У вас недостаточно монет (нужно {}, у вас {})!",
                    format_spaces(session_snap.bet),
                    format_spaces(t_bal)
                )),
                true,
            )
            .await;
        return;
    }

    // Atomically mark running before debiting target
    {
        let Some(mut s) = state.active_dice_duels.get_mut(&key) else {
            return;
        };
        if s.state != "pending" {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Этот вызов больше не активен."), true)
                .await;
            return;
        }
        s.state = "running".to_string();
    }

    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, session_snap.target_id, -session_snap.bet, Some(0))
            .await,
        Ok(Some(_))
    ) {
        if let Some(mut s) = state.active_dice_duels.get_mut(&key) {
            s.state = "pending".to_string();
        }
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Ошибка списания ставки."), true)
            .await;
        return;
    }

    if let Some(mut s) = state.active_dice_duels.get_mut(&key) {
        s.target_debited = true;
    }

    let _ = bot
        .answer_callback_query(&cb.id, Some("⚔️ Вызов принят! Кубики брошены!"), false)
        .await;
    let _ = bot
        .edit_message_reply_markup(EditMessageReplyMarkupParams {
            chat_id,
            message_id: msg.message_id,
            reply_markup: None,
        })
        .await;

    let mut running = session_snap;
    running.target_debited = true;
    running.state = "running".to_string();
    run_duel_impl(state, bot, running).await;
}

pub async fn cb_duel_decline(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Некорректный вызов."), false)
            .await;
        return;
    };
    let Some(challenger_id) = cb
        .data
        .as_deref()
        .and_then(|s| s.split(':').nth(1))
        .and_then(|s| s.parse::<i64>().ok())
    else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Некорректный вызов."), false)
            .await;
        return;
    };

    let chat_id = msg.chat.id;
    let key = (chat_id, challenger_id);
    let Some(session_snap) = state.active_dice_duels.get(&key).map(|s| s.clone()) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Дуэль уже завершена."), true)
            .await;
        return;
    };
    if session_snap.state != "pending" {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Этот вызов больше не активен."), true)
            .await;
        return;
    }
    if cb.from.id != session_snap.target_id && cb.from.id != session_snap.challenger_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("🚫 Вы не участник этой дуэли."), true)
            .await;
        return;
    }

    let Some((_, removed)) = state
        .active_dice_duels
        .remove_if(&key, |_, cur| cur.state == "pending")
    else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Дуэль уже завершена."), true)
            .await;
        return;
    };
    refund_session(state, &removed, "Duel Decline Refund").await;
    let text = format!(
        "🏳️ {} отклонил дуэль.\n\nСтавка <b>{}</b> монет возвращена {}.",
        mention(cb.from.id, &cb.from.full_name()),
        format_spaces(session_snap.bet),
        mention(session_snap.challenger_id, &session_snap.challenger_name)
    );
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, text))
        .await;
    let _ = bot
        .answer_callback_query(&cb.id, Some("Дуэль отменена."), false)
        .await;
}

async fn run_duel_impl(state: &AppState, bot: &BotClient, session: DiceDuelSession) {
    let chat_id = session.chat_id;
    let c_mention = mention(session.challenger_id, &session.challenger_name);
    let t_mention = mention(session.target_id, &session.target_name);
    let (total_pot, tax, win_prize) =
        compute_duel_pot_and_tax(session.bet, state.config.duel_tax_percent);

    let intro = format!(
        "⚔️ <b>ДУЭЛЬ НАЧАЛАСЬ!</b>\n\n\
         🔴 {c_mention}\n\
         🔵 {t_mention}\n\n\
         💰 Банк дуэли: <b>{}</b> монет\n\
         Бросаем кубики...",
        format_spaces(total_pot)
    );
    let _ = bot.send_html(chat_id, intro).await;
    tokio::time::sleep(Duration::from_millis(600)).await;

    let _ = bot
        .send_html(chat_id, format!("🔴 {c_mention} бросает кубик..."))
        .await;
    let c_roll = match bot.send_dice(chat_id, "🎲").await {
        Ok(m) => m.dice.map(|d| d.value).unwrap_or(1),
        Err(_) => {
            refund_session(state, &session, "Duel Interrupted Refund").await;
            return;
        }
    };
    tokio::time::sleep(Duration::from_millis(900)).await;

    let _ = bot
        .send_html(chat_id, format!("🔵 {t_mention} бросает кубик..."))
        .await;
    let t_roll = match bot.send_dice(chat_id, "🎲").await {
        Ok(m) => m.dice.map(|d| d.value).unwrap_or(1),
        Err(_) => {
            refund_session(state, &session, "Duel Interrupted Refund").await;
            return;
        }
    };
    tokio::time::sleep(Duration::from_millis(900)).await;

    let scores = format!(
        "\n\n📊 <b>Результаты бросков:</b>\n\
         🔴 {c_mention}: <b>{c_roll}</b> 🎲\n\
         🔵 {t_mention}: <b>{t_roll}</b> 🎲"
    );

    let result = if c_roll > t_roll {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, session.challenger_id, win_prize, None)
            .await;
        format!(
            "🏆 <b>ПОБЕДИТЕЛЬ: {c_mention}!</b>\nВыигрыш: <b>+{}</b> монет!\n<i>(Комиссия стола: {} монет)</i>",
            format_spaces(win_prize),
            format_spaces(tax)
        )
    } else if t_roll > c_roll {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, session.target_id, win_prize, None)
            .await;
        format!(
            "🏆 <b>ПОБЕДИТЕЛЬ: {t_mention}!</b>\nВыигрыш: <b>+{}</b> монет!\n<i>(Комиссия стола: {} монет)</i>",
            format_spaces(win_prize),
            format_spaces(tax)
        )
    } else {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, session.challenger_id, session.bet, None)
            .await;
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, session.target_id, session.bet, None)
            .await;
        format!(
            "🤝 <b>НИЧЬЯ!</b>\nОба выбросили <b>{c_roll}</b>! Ставки полностью возвращены игрокам."
        )
    };

    cleanup_session(state, chat_id, session.challenger_id, session.target_id).await;
    let _ = bot
        .send_html(chat_id, format!("⚔️ <b>ИТОГ ДУЭЛИ</b>{scores}\n\n{result}"))
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duel_bet_and_tax() {
        assert_eq!(parse_duel_bet("1_500", 50), 1500);
        assert_eq!(parse_duel_bet("", 50), 50);
        assert_eq!(compute_duel_pot_and_tax(1000, 0.02), (2000, 40, 1960));
    }
}
