use std::sync::Arc;
use std::time::Duration;

use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, Message,
    SendMessageParams,
};
use rand::Rng;

use crate::cards::{calculate_score, format_cards, get_baccarat_score, get_random_card, Card};
use crate::casino_utils::ask_casino_confirmation;
use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::game_ai::{predict_move, register_outcome, train_on_move};
use crate::seasons::{get_glitch_text, get_season_string};
use crate::state::{AppState, BlackjackSession};
use crate::utils::{check_maintenance, format_spaces, schedule_delete};

const DICE_EMOJIS: [&str; 6] = ["1️⃣", "2️⃣", "3️⃣", "4️⃣", "5️⃣", "6️⃣"];

fn is_creator_uid(state: &AppState, user_id: i64) -> bool {
    user_id == state.config.creator_id || state.config.creator_ids.contains(&user_id)
}

async fn validate_card_bet(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
    usage: &str,
) -> Option<i64> {
    let user = message.from.as_ref()?;
    let chat_id = message.chat.id;
    let Some(bet_str) = raw_args.split_whitespace().next() else {
        let _ = bot.send_html(chat_id, usage).await;
        return None;
    };
    let Ok(bet) = bet_str.parse::<i64>() else {
        let _ = bot
            .send_html(chat_id, "Ставка должна быть числом от 100 до 50,000,000 сыроежек.")
            .await;
        return None;
    };
    if !(100..=50_000_000).contains(&bet) {
        let _ = bot
            .send_html(chat_id, "Ставка должна быть числом от 100 до 50,000,000 сыроежек.")
            .await;
        return None;
    }

    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user.id, None, None)
        .await
    else {
        return None;
    };
    let sick = get_active_diseases(
        &state.db,
        &state.cache,
        &state.user_mgr,
        chat_id,
        user.id,
        Some(&data),
    )
    .await;
    if sick.iter().any(|d| d == "gonorrhea") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Гонорея</b>: Крупье брезгует пускать тебя за стол. Игра запрещена!",
            )
            .await;
        return None;
    }

    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if balance - bet < -5000 {
        let _ = bot
            .send_html(chat_id, "Ваш кредитный лимит (-5000) исчерпан. Пополните баланс.")
            .await;
        return None;
    }
    Some(bet)
}

fn bj_keyboard(game_id: &str, user_id: i64) -> kazik_tg::InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button("🎯 Ещё (Hit)", format!("bj_hit_{game_id}_{user_id}"))
        .button("✋ Хватит (Stand)", format!("bj_stand_{game_id}_{user_id}"))
        .adjust(2)
        .as_markup()
}

fn format_bj_board(session: &BlackjackSession, reveal_dealer: bool) -> String {
    let p_score = calculate_score(&session.player_cards);
    let p_hand = format_cards(&session.player_cards);
    if reveal_dealer {
        let d_score = calculate_score(&session.dealer_cards);
        let d_hand = format_cards(&session.dealer_cards);
        format!(
            "🃏 <b>{}</b>\n\n\
             👤 Игрок: <b>{}</b>\n\
             💰 Ставка: <b>{}</b> сыр.\n\n\
             🖐 Ваша рука ({p_score}): <code>{p_hand}</code>\n\
             🎩 Рука крупье ({d_score}): <code>{d_hand}</code>",
            session.title,
            escape_html(&session.full_name),
            format_spaces(session.bet),
        )
    } else {
        let shown = session
            .dealer_cards
            .first()
            .map(Card::display)
            .unwrap_or_default();
        format!(
            "🃏 <b>{}</b>\n\n\
             👤 Игрок: <b>{}</b>\n\
             💰 Ставка: <b>{}</b> сыр.\n\n\
             🖐 Ваша рука ({p_score}): <code>{p_hand}</code>\n\
             🎩 Рука крупье (?): <code>{shown} 🂠</code>",
            session.title,
            escape_html(&session.full_name),
            format_spaces(session.bet),
        )
    }
}

// ───────────────────────── /bj ─────────────────────────
pub async fn cmd_blackjack(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if check_maintenance(&state.db, &state.cache).await && !is_creator_uid(state, user.id) {
        let _ = bot
            .send_html(message.chat.id, "🛠️ Казино закрыто на техническое обслуживание.")
            .await;
        return;
    }
    if let Some(bet) = validate_card_bet(
        state,
        bot,
        message,
        raw_args,
        "Укажите ставку: <code>/bj 100</code>",
    )
    .await
    {
        ask_casino_confirmation(bot, message, "blackjack", bet, None).await;
    }
}

pub async fn cb_blackjack_confirm(state: &AppState, bot: &Arc<BotClient>, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    let Some(bet) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) else {
        return;
    };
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
    let confirm_msg_id = msg.message_id;

    if !state.confirm_locks.try_acquire(chat_id, confirm_msg_id) {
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
        state.confirm_locks.release(chat_id, confirm_msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств!"), true)
            .await;
        return;
    }

    let _ = bot.delete_message(chat_id, confirm_msg_id).await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;

    let title = get_season_string(&state.db, &state.cache, "bj_start", "БЛЭКДЖЕК").await;
    let win_title = get_season_string(&state.db, &state.cache, "bj_win", "БЛЭКДЖЕК!").await;
    let full_name = cb.from.full_name();

    let user_doc = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
        .ok();
    let is_vip = user_doc
        .as_ref()
        .and_then(|d| d.get("is_vip"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if is_creator_uid(state, user_id) {
        let p_cards = vec![Card::new("A", "♠"), Card::new("K", "♠")];
        let d_cards = vec![Card::new("7", "♣"), Card::new("9", "♦")];
        let mut payout = bet + ((bet as f64) * 1.5) as i64;
        if is_vip {
            payout += ((bet as f64) * 0.15) as i64;
        }
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, payout, None)
            .await;
        let text = get_glitch_text(
            &state.db,
            &state.cache,
            &format!(
                "🃏 <b>{title}</b>\n\n\
                 🖐 Ваша рука (21): <code>{}</code>\n\
                 🎩 Рука крупье (16): <code>{}</code>\n\n\
                 💎 <b>{win_title}</b> Натуральный блэкджек! Выиграно: <b>{}</b> сыр.{}",
                format_cards(&p_cards),
                format_cards(&d_cards),
                format_spaces(payout - bet),
                if is_vip { " (👑 VIP +10%)" } else { "" }
            ),
        )
        .await;
        if let Ok(sent) = bot.send_html(chat_id, text).await {
            schedule_delete(Arc::clone(bot), chat_id, vec![sent.message_id], 40);
        }
        state.confirm_locks.release(chat_id, confirm_msg_id);
        return;
    }

    let p_cards = vec![get_random_card(), get_random_card()];
    let d_cards = vec![get_random_card(), get_random_card()];
    let p_score = calculate_score(&p_cards);

    if p_score == 21 {
        let mut payout = bet + ((bet as f64) * 1.5) as i64;
        if is_vip {
            payout += ((bet as f64) * 0.15) as i64;
        }
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, payout, None)
            .await;
        let text = get_glitch_text(
            &state.db,
            &state.cache,
            &format!(
                "🃏 <b>{title}</b>\n\n\
                 🖐 Ваша рука (21): <code>{}</code>\n\
                 🎩 Рука крупье ({}): <code>{}</code>\n\n\
                 💎 <b>{win_title}</b> Натуральный 21! Выиграно: <b>{}</b> сыр.{}",
                format_cards(&p_cards),
                calculate_score(&d_cards),
                format_cards(&d_cards),
                format_spaces(payout - bet),
                if is_vip { " (👑 VIP +10%)" } else { "" }
            ),
        )
        .await;
        if let Ok(sent) = bot.send_html(chat_id, text).await {
            schedule_delete(Arc::clone(bot), chat_id, vec![sent.message_id], 40);
        }
        state.confirm_locks.release(chat_id, confirm_msg_id);
        return;
    }

    let game_id = format!("{}", (now_secs() * 1000.0) as u64 % 1_000_000_000);
    let session = BlackjackSession {
        game_id: game_id.clone(),
        user_id,
        chat_id,
        full_name,
        bet,
        player_cards: p_cards,
        dealer_cards: d_cards,
        title,
        processing: false,
    };

    let board = format_bj_board(&session, false);
    let markup = bj_keyboard(&game_id, user_id);
    if let Ok(sent) = bot
        .send_message(SendMessageParams::new(chat_id, board).markup(Some(markup)))
        .await
    {
        state
            .active_bj_games
            .insert((chat_id, sent.message_id), session);
    } else {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, bet, None)
            .await;
    }
    state.confirm_locks.release(chat_id, confirm_msg_id);
}

pub async fn cb_blackjack_action(state: &AppState, bot: &Arc<BotClient>, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let is_hit = data.starts_with("bj_hit_");
    let rest = if is_hit {
        data.strip_prefix("bj_hit_").unwrap_or("")
    } else {
        data.strip_prefix("bj_stand_").unwrap_or("")
    };
    let parts: Vec<&str> = rest.split('_').collect();
    if parts.len() != 2 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let game_id = parts[0];
    let Ok(owner_id) = parts[1].parse::<i64>() else {
        return;
    };
    if cb.from.id != owner_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Это не ваша игра!"), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let msg_id = msg.message_id;

    let mut session = {
        let Some(mut entry) = state.active_bj_games.get_mut(&(chat_id, msg_id)) else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Игра уже завершена."), true)
                .await;
            return;
        };
        if entry.game_id != game_id {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Игра устарела."), true)
                .await;
            return;
        }
        if entry.processing {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Подождите..."), false)
                .await;
            return;
        }
        entry.processing = true;
        entry.clone()
    };

    let _ = bot.answer_callback_query(&cb.id, None, false).await;

    let base_chance = state
        .chances
        .get_user_win_chance(
            &state.config,
            &state.db,
            &state.cache,
            &state.user_mgr,
            chat_id,
            owner_id,
            "blackjack",
            35,
        )
        .await;

    // Train & predict AI memory
    let user_doc = state
        .user_mgr
        .get_user_data(chat_id, owner_id, None, None)
        .await
        .ok();
    let ai_mem_opt = user_doc.as_ref().and_then(|d| d.get("ai_memory"));
    let pred = predict_move(ai_mem_opt, "blackjack");
    let player_move_code = if is_hit { "h" } else { "s" };
    let mut updated_ai = train_on_move(ai_mem_opt, player_move_code, "blackjack");

    let mut effective_chance = base_chance;
    if pred.confidence >= 0.35 && pred.predicted_player_move == player_move_code {
        effective_chance = (base_chance - (pred.confidence * 15.0) as i64).max(10);
    }

    if is_hit {
        let (card, bust_saved) = {
            let mut rng = rand::thread_rng();
            let mut drawn = get_random_card();
            let mut saved = false;
            let mut test_hand = session.player_cards.clone();
            test_hand.push(drawn.clone());
            if calculate_score(&test_hand) > 21 && rng.gen_range(1..=100) <= 5 {
                drawn = Card::new("2", "♣");
                saved = true;
            }
            (drawn, saved)
        };
        session.player_cards.push(card);
        let new_score = calculate_score(&session.player_cards);

        if new_score > 21 {
            state.active_bj_games.remove(&(chat_id, msg_id));
            updated_ai = register_outcome(Some(&updated_ai), 1, "blackjack");
            let _ = state
                .user_mgr
                .update_user_field(chat_id, owner_id, "ai_memory", updated_ai)
                .await;

            let mut text = format_bj_board(&session, true);
            text.push_str(&format!(
                "\n\n💥 <b>ПЕРЕБОР ({new_score})!</b> Вы проиграли <b>{}</b> сыроежек.",
                format_spaces(session.bet)
            ));
            let text = get_glitch_text(&state.db, &state.cache, &text).await;
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(chat_id, msg_id, text))
                .await;
            schedule_delete(Arc::clone(bot), chat_id, vec![msg_id], 40);
            return;
        }

        if new_score < 21 {
            session.processing = false;
            let mut text = format_bj_board(&session, false);
            if bust_saved {
                text.push_str("\n🍀 <i>Чудом избежали перебора!</i>");
            }
            let _ = state
                .user_mgr
                .update_user_field(chat_id, owner_id, "ai_memory", updated_ai)
                .await;
            let markup = bj_keyboard(&session.game_id, owner_id);
            state.active_bj_games.insert((chat_id, msg_id), session);
            let _ = bot
                .edit_message_text(
                    EditMessageTextParams::new(chat_id, msg_id, text).markup(Some(markup)),
                )
                .await;
            return;
        }
        // new_score == 21 falls through to dealer resolution
    }

    // Dealer phase (stand or exact 21)
    state.active_bj_games.remove(&(chat_id, msg_id));
    let p_score = calculate_score(&session.player_cards);
    let desired_player_win = {
        let mut rng = rand::thread_rng();
        rng.gen_range(1..=100) <= effective_chance
    };

    while calculate_score(&session.dealer_cards) < 17 {
        let next_card = {
            let cur_d = calculate_score(&session.dealer_cards);
            let mut chosen = get_random_card();
            if !desired_player_win && cur_d < 21 {
                for _ in 0..5 {
                    let cand = get_random_card();
                    let mut sim = session.dealer_cards.clone();
                    sim.push(cand.clone());
                    let s = calculate_score(&sim);
                    if s <= 21 && s >= p_score {
                        chosen = cand;
                        break;
                    }
                }
            }
            chosen
        };
        session.dealer_cards.push(next_card);
        let progress = format_bj_board(&session, true);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(chat_id, msg_id, progress))
            .await;
        tokio::time::sleep(Duration::from_millis(700)).await;
    }

    let d_score = calculate_score(&session.dealer_cards);
    let is_vip = user_doc
        .as_ref()
        .and_then(|d| d.get("is_vip"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let mut final_text = format_bj_board(&session, true);
    if d_score > 21 || p_score > d_score {
        let mut profit = session.bet;
        if is_vip {
            profit += ((session.bet as f64) * 0.10) as i64;
        }
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, owner_id, session.bet + profit, None)
            .await;
        updated_ai = register_outcome(Some(&updated_ai), -1, "blackjack");
        let win_label =
            get_season_string(&state.db, &state.cache, "bj_win", "ПОБЕДА!").await;
        final_text.push_str(&format!(
            "\n\n🎉 <b>{win_label}</b> Вы выиграли <b>{}</b> сыроежек!{}",
            format_spaces(profit),
            if is_vip { " (👑 VIP +10%)" } else { "" }
        ));
    } else if p_score == d_score {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, owner_id, session.bet, None)
            .await;
        updated_ai = register_outcome(Some(&updated_ai), 0, "blackjack");
        final_text.push_str("\n\n🤝 <b>НИЧЬЯ!</b> Ставка возвращена.");
    } else {
        updated_ai = register_outcome(Some(&updated_ai), 1, "blackjack");
        final_text.push_str(&format!(
            "\n\n❌ <b>КРУПЬЕ ПОБЕДИЛ.</b> Вы проиграли <b>{}</b> сыроежек.",
            format_spaces(session.bet)
        ));
    }

    let _ = state
        .user_mgr
        .update_user_field(chat_id, owner_id, "ai_memory", updated_ai)
        .await;
    let final_text = get_glitch_text(&state.db, &state.cache, &final_text).await;
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg_id, final_text))
        .await;
    schedule_delete(Arc::clone(bot), chat_id, vec![msg_id], 40);
}

// ───────────────────────── /baccarat ─────────────────────────
pub async fn cmd_baccarat(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if check_maintenance(&state.db, &state.cache).await && !is_creator_uid(state, user.id) {
        let _ = bot
            .send_html(message.chat.id, "🛠️ Казино закрыто на техническое обслуживание.")
            .await;
        return;
    }
    if let Some(bet) = validate_card_bet(
        state,
        bot,
        message,
        raw_args,
        "Укажите ставку: <code>/baccarat 100</code>",
    )
    .await
    {
        ask_casino_confirmation(bot, message, "baccarat", bet, None).await;
    }
}

pub async fn cb_baccarat_confirm(state: &AppState, bot: &Arc<BotClient>, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    let Some(bet) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) else {
        return;
    };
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
    let confirm_msg_id = msg.message_id;

    if !state.confirm_locks.try_acquire(chat_id, confirm_msg_id) {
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
        state.confirm_locks.release(chat_id, confirm_msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств!"), true)
            .await;
        return;
    }

    let _ = bot.delete_message(chat_id, confirm_msg_id).await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;

    let win_chance = if is_creator_uid(state, user_id) {
        100
    } else {
        state
            .chances
            .get_user_win_chance(
                &state.config,
                &state.db,
                &state.cache,
                &state.user_mgr,
                chat_id,
                user_id,
                "baccarat",
                35,
            )
            .await
    };

    let (p_cards, b_cards, p_score, b_score) = {
        let mut rng = rand::thread_rng();
        let roll = rng.gen_range(1..=100);
        let want_win = is_creator_uid(state, user_id) || roll <= win_chance;
        loop {
            let mut pc = vec![get_random_card(), get_random_card()];
            if get_baccarat_score(&pc) < 6 {
                pc.push(get_random_card());
            }
            let mut bc = vec![get_random_card(), get_random_card()];
            if get_baccarat_score(&bc) < 6 {
                bc.push(get_random_card());
            }
            let ps = get_baccarat_score(&pc);
            let bs = get_baccarat_score(&bc);
            if want_win && ps > bs {
                break (pc, bc, ps, bs);
            }
            if !want_win && bs >= ps {
                break (pc, bc, ps, bs);
            }
        }
    };

    let is_vip = state
        .user_mgr
        .get_user_data(chat_id, user_id, None, None)
        .await
        .ok()
        .and_then(|d| d.get("is_vip").and_then(|v| v.as_bool()))
        .unwrap_or(false);

    let mut text = format!(
        "🎩 <b>БАККАРА</b>\n\n\
         👤 Игрок: <b>{}</b>\n\
         💰 Ставка: <b>{}</b> сыр.\n\n\
         🖐 Ваши карты (очки: <b>{p_score}</b>): <code>{}</code>\n\
         🏦 Карты банкира (очки: <b>{b_score}</b>): <code>{}</code>\n\n",
        escape_html(&cb.from.full_name()),
        format_spaces(bet),
        format_cards(&p_cards),
        format_cards(&b_cards),
    );

    if p_score > b_score {
        let mut profit = bet;
        if is_vip {
            profit += ((bet as f64) * 0.10) as i64;
        }
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, bet + profit, None)
            .await;
        text.push_str(&format!(
            "🎉 <b>ПОБЕДА ИГРОКА!</b> Вы выиграли <b>{}</b> сыроежек.{}",
            format_spaces(profit),
            if is_vip { " (👑 VIP +10%)" } else { "" }
        ));
    } else if p_score == b_score {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, bet, None)
            .await;
        text.push_str("🤝 <b>НИЧЬЯ!</b> Ставка возвращена.");
    } else {
        text.push_str(&format!(
            "❌ <b>БАНКИР ВЫИГРАЛ.</b> Вы проиграли <b>{}</b> сыроежек.",
            format_spaces(bet)
        ));
    }

    let text = get_glitch_text(&state.db, &state.cache, &text).await;
    if let Ok(sent) = bot.send_html(chat_id, text).await {
        schedule_delete(Arc::clone(bot), chat_id, vec![sent.message_id], 40);
    }
    state.confirm_locks.release(chat_id, confirm_msg_id);
}

// ───────────────────────── /craps ─────────────────────────
pub async fn cmd_craps(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if check_maintenance(&state.db, &state.cache).await && !is_creator_uid(state, user.id) {
        let _ = bot
            .send_html(message.chat.id, "🛠️ Казино закрыто на техническое обслуживание.")
            .await;
        return;
    }
    if let Some(bet) = validate_card_bet(
        state,
        bot,
        message,
        raw_args,
        "Укажите ставку: <code>/craps 100</code>",
    )
    .await
    {
        ask_casino_confirmation(bot, message, "craps", bet, None).await;
    }
}

pub async fn cb_craps_confirm(state: &AppState, bot: &Arc<BotClient>, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    let Some(bet) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) else {
        return;
    };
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
    let confirm_msg_id = msg.message_id;

    if !state.confirm_locks.try_acquire(chat_id, confirm_msg_id) {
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
        state.confirm_locks.release(chat_id, confirm_msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств!"), true)
            .await;
        return;
    }

    let _ = bot.delete_message(chat_id, confirm_msg_id).await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;

    let win_chance = if is_creator_uid(state, user_id) {
        100
    } else {
        state
            .chances
            .get_user_win_chance(
                &state.config,
                &state.db,
                &state.cache,
                &state.user_mgr,
                chat_id,
                user_id,
                "craps",
                35,
            )
            .await
    };

    let (won, log_lines) = {
        let mut rng = rand::thread_rng();
        let should_win = is_creator_uid(state, user_id) || rng.gen_range(1..=100) <= win_chance;

        loop {
            let d1 = rng.gen_range(1..=6usize);
            let d2 = rng.gen_range(1..=6usize);
            let sum = d1 + d2;
            let mut lines = vec![format!(
                "🎯 Бросок Come-Out: {} + {} = <b>{sum}</b>",
                DICE_EMOJIS[d1 - 1],
                DICE_EMOJIS[d2 - 1]
            )];

            if matches!(sum, 7 | 11) {
                if should_win {
                    break (true, lines);
                }
                continue;
            }
            if matches!(sum, 2 | 3 | 12) {
                if !should_win {
                    break (false, lines);
                }
                continue;
            }

            let point = sum;
            lines.push(format!("📍 Установлен Поинт: <b>{point}</b>"));
            let mut outcome = None;
            for _ in 0..10 {
                let r1 = rng.gen_range(1..=6usize);
                let r2 = rng.gen_range(1..=6usize);
                let r_sum = r1 + r2;
                lines.push(format!(
                    "🎲 Бросок: {} + {} = <b>{r_sum}</b>",
                    DICE_EMOJIS[r1 - 1],
                    DICE_EMOJIS[r2 - 1]
                ));
                if r_sum == point {
                    outcome = Some(true);
                    break;
                } else if r_sum == 7 {
                    outcome = Some(false);
                    break;
                }
            }
            if let Some(res_win) = outcome {
                if res_win == should_win {
                    break (res_win, lines);
                }
            } else if !should_win {
                lines.push("⏳ Лимит бросков (11) исчерпан — ничья в пользу дома.".into());
                break (false, lines);
            }
        }
    };

    let is_vip = state
        .user_mgr
        .get_user_data(chat_id, user_id, None, None)
        .await
        .ok()
        .and_then(|d| d.get("is_vip").and_then(|v| v.as_bool()))
        .unwrap_or(false);

    let mut text = format!(
        "🎲 <b>КРАПС (CRAPS)</b>\n\n\
         👤 Игрок: <b>{}</b>\n\
         💰 Ставка: <b>{}</b> сыр.\n\n\
         {}\n\n",
        escape_html(&cb.from.full_name()),
        format_spaces(bet),
        log_lines.join("\n"),
    );

    if won {
        let mut profit = bet;
        if is_vip {
            profit += ((bet as f64) * 0.10) as i64;
        }
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, bet + profit, None)
            .await;
        text.push_str(&format!(
            "🎉 <b>ПОБЕДА!</b> Вы выиграли <b>{}</b> сыроежек!{}",
            format_spaces(profit),
            if is_vip { " (👑 VIP +10%)" } else { "" }
        ));
    } else {
        text.push_str(&format!(
            "❌ <b>СЕМЁРКА / CRAPS!</b> Вы проиграли <b>{}</b> сыроежек.",
            format_spaces(bet)
        ));
    }

    let text = get_glitch_text(&state.db, &state.cache, &text).await;
    if let Ok(sent) = bot.send_html(chat_id, text).await {
        schedule_delete(Arc::clone(bot), chat_id, vec![sent.message_id], 40);
    }
    state.confirm_locks.release(chat_id, confirm_msg_id);
}
