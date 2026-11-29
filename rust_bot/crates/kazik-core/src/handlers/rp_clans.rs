use std::sync::Arc;
use std::time::Duration;

use kazik_db::user_manager::{now_secs, record_unsettled_transfer};
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, Message,
    SendMessageParams,
};
use rand::Rng;
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::diseases::get_active_diseases;
use crate::economy_utils::calculate_progressive_tax;
use crate::escape::escape_html;
use crate::seasons::{get_glitch_text, get_season_config};
use crate::state::{AppState, ClanInvite, DuelPlayer, TacticalDuel};

// ══════════════════════ БРАКИ ══════════════════════
pub async fn cmd_marry(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Ответьте на сообщение человека, которому хотите предложить брак.")
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };
    if user.id == target.id {
        let _ = bot.send_html(chat_id, "Нельзя вступить в брак с самим собой.").await;
        return;
    }
    if target.is_bot {
        let _ = bot.send_html(chat_id, "Нельзя вступить в брак с ботом.").await;
        return;
    }

    let sick = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user.id, None).await;
    if sick.iter().any(|d| d == "donovanosis") {
        let _ = bot
            .send_html(chat_id, "🦠 <b>Донованоз</b>: Строгий запрет на заключение браков. Вылечитесь сначала.")
            .await;
        return;
    }

    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, user.id, None, None).await else { return };
    let Ok(t_data) = state.user_mgr.get_user_data(chat_id, target.id, None, None).await else { return };
    if u_data.get("partner").and_then(|v| v.as_i64()).is_some() {
        let _ = bot.send_html(chat_id, "Вы уже в браке!").await;
        return;
    }
    if t_data.get("partner").and_then(|v| v.as_i64()).is_some() {
        let _ = bot.send_html(chat_id, "Этот человек уже в браке!").await;
        return;
    }

    let marriage_id = format!("{chat_id}_{}_{}", user.id, target.id);
    state.active_marriages.insert(marriage_id.clone(), 0);

    let kb = InlineKeyboardBuilder::new()
        .button("Да", format!("marry_yes_{marriage_id}"))
        .button("Нет", format!("marry_no_{marriage_id}"))
        .adjust(2)
        .as_markup();

    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "💍 <b>Предложение руки и сердца!</b>\n\n\
                     Пользователь <b>{}</b> предлагает <b>{}</b> стать партнерами.\n\n\
                     <i>Зрители могут отправлять свадебные подарки, написав реплаем 'Подарок [сумма]' на это сообщение!</i>",
                    escape_html(&user.full_name()),
                    escape_html(&target.full_name()),
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cmd_gift(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let Some(reply) = &message.reply_to_message else { return };
    let Some(rm) = &reply.reply_markup else { return };
    let Some(amt_str) = raw_args.split_whitespace().next() else { return };
    let Ok(amount) = amt_str.parse::<i64>() else { return };
    if amount <= 0 {
        return;
    }

    let mut marriage_id: Option<String> = None;
    for row in &rm.inline_keyboard {
        for btn in row {
            if let Some(cb) = &btn.callback_data {
                if let Some(id) = cb.strip_prefix("marry_yes_") {
                    marriage_id = Some(id.to_string());
                    break;
                }
            }
        }
    }
    let Some(mid) = marriage_id else { return };
    if !state.active_marriages.contains_key(&mid) {
        return;
    }

    let chat_id = message.chat.id;
    let res = state
        .user_mgr
        .update_user_balance(chat_id, user.id, -amount, Some(0))
        .await;
    if !matches!(res, Ok(Some(_))) {
        let _ = bot
            .send_html(chat_id, "У вас недостаточно сыроежек для такого подарка.")
            .await;
        return;
    }
    if let Some(mut entry) = state.active_marriages.get_mut(&mid) {
        *entry = entry.saturating_add(amount);
    }
    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🎁 <b>{}</b> вложил <b>{amount}</b> сыроежек в свадебный бюджет!",
                escape_html(&user.full_name())
            ),
        )
        .await;
}

pub async fn cb_marry(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let rest = if let Some(r) = data.strip_prefix("marry_yes_") {
        ("yes", r)
    } else if let Some(r) = data.strip_prefix("marry_no_") {
        ("no", r)
    } else {
        return;
    };
    let (action, marriage_id) = rest;
    let parts: Vec<&str> = marriage_id.split('_').collect();
    if parts.len() < 3 {
        return;
    }
    let (Ok(chat_id), Ok(proposer_id), Ok(target_id)) = (
        parts[0].parse::<i64>(),
        parts[1].parse::<i64>(),
        parts[2].parse::<i64>(),
    ) else {
        return;
    };

    if cb.from.id != target_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Это предложение не для вас!"), true)
            .await;
        return;
    }
    let Some((_, gift_amount)) = state.active_marriages.remove(marriage_id) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Предложение больше не действительно."), true)
            .await;
        return;
    };
    let Some(msg) = &cb.message else { return };

    if action == "no" {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                msg.chat.id,
                msg.message_id,
                "💔 Предложение отклонено. Свадьба отменяется.",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if proposer_id == target_id {
        return;
    }
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, proposer_id);
    let (id1, id2) = state.user_mgr.ordered_user_pair(eff_cid, proposer_id, target_id);
    let l1 = state.user_mgr.get_user_lock(eff_cid, id1);
    let l2 = state.user_mgr.get_user_lock(eff_cid, id2);
    let _g1 = l1.lock().await;
    let _g2 = l2.lock().await;
    let Ok(mut p_data) = state.user_mgr.get_user_data_locked(eff_cid, proposer_id, None, None).await else {
        return;
    };
    let Ok(mut t_data) = state.user_mgr.get_user_data_locked(eff_cid, target_id, None, None).await else {
        return;
    };
    if p_data.get("partner").and_then(|v| v.as_i64()).is_some()
        || t_data.get("partner").and_then(|v| v.as_i64()).is_some()
    {
        drop(_g2);
        drop(_g1);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                msg.chat.id,
                msg.message_id,
                "❌ Один из игроков уже состоит в браке.",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    p_data["partner"] = json!(target_id);
    t_data["partner"] = json!(proposer_id);
    let mut text = String::from("🎉 <b>СВАДЬБА!</b> 🎉\n\nПоздравляем новую пару! 💍");
    if gift_amount > 0 {
        let half = gift_amount / 2;
        let rem = gift_amount - half;
        let p_bal = p_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        let t_bal = t_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        p_data["balance"] = json!(p_bal.saturating_add(half));
        t_data["balance"] = json!(t_bal.saturating_add(rem));
        text.push_str(&format!(
            "\n\nСвадебный банк составил <b>{gift_amount}</b> сыроежек. Деньги разделены поровну между молодоженами!"
        ));
    }
    state.user_mgr.set_in_cache(eff_cid, proposer_id, p_data).await;
    state.user_mgr.set_in_cache(eff_cid, target_id, t_data).await;
    state.user_mgr.mark_dirty(eff_cid, proposer_id);
    state.user_mgr.mark_dirty(eff_cid, target_id);
    drop(_g2);
    drop(_g1);
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, proposer_id).await;
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, target_id).await;
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(msg.chat.id, msg.message_id, text))
        .await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cmd_divorce(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Ok(data) = state.user_mgr.get_user_data(chat_id, user.id, None, None).await else {
        return;
    };
    let Some(partner_id) = data.get("partner").and_then(|v| v.as_i64()) else {
        let _ = bot.send_html(chat_id, "Вы не в браке.").await;
        return;
    };
    let _ = state.user_mgr.update_user_field(chat_id, user.id, "partner", Value::Null).await;
    let _ = state.user_mgr.update_user_field(chat_id, partner_id, "partner", Value::Null).await;
    let _ = bot.send_html(chat_id, "💔 Вы успешно расторгли брак.").await;
}

// ══════════════════════ РП И КАРМА ══════════════════════
fn rp_template(cmd_lower: &str, season_id: &str, season_active: bool) -> Option<&'static str> {
    match cmd_lower {
        "обнять" => Some("🤗 <b>{user}</b> нежно обнял(а) <b>{target}</b>"),
        "поцеловать" => Some("💋 <b>{user}</b> поцеловал(а) <b>{target}</b>"),
        "ударить" => Some("👊 <b>{user}</b> сильно ударил(а) <b>{target}</b>"),
        "кусь" => Some("🧛‍♂️ <b>{user}</b> сделал(а) кусь <b>{target}</b>"),
        "погладить" => Some("✋ <b>{user}</b> погладил(а) <b>{target}</b> по голове"),
        "укусить" => Some("🧛‍♂️ <b>{user}</b> укусил(а) <b>{target}</b>"),
        "поделиться водой" if season_active && season_id == "backrooms" => {
            Some("🍶 <b>{user}</b> поделился миндальной водой с <b>{target}</b>")
        }
        "вместе бежать" if season_active && season_id == "backrooms" => {
            Some("🏃‍♂️ <b>{user}</b> и <b>{target}</b> вместе убегают от Сущности!")
        }
        "напугать" if season_active && season_id == "backrooms" => {
            Some("👻 <b>{user}</b> выскочил(а) из-за угла и напугал(а) <b>{target}</b>!")
        }
        _ => None,
    }
}

fn is_karma_trigger(lower: &str) -> bool {
    matches!(lower, "+" | "спасибо" | "спс" | "rep" | "реп" | "уважение")
}

pub async fn try_handle_rp_or_karma(state: &AppState, bot: &BotClient, message: &Message) -> bool {
    let Some(user) = &message.from else { return false };
    let Some(reply) = &message.reply_to_message else { return false };
    let Some(target) = &reply.from else { return false };

    let lower = message.content_text().trim().to_lowercase();
    let cfg = get_season_config(&state.db, &state.cache).await;
    let s_active = cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
    let s_id = cfg.get("id").and_then(|v| v.as_str()).unwrap_or("");

    if let Some(tpl) = rp_template(&lower, s_id, s_active) {
        let chat_id = message.chat.id;
        let has_condom = state
            .user_mgr
            .remove_item_from_inventory(chat_id, user.id, "condom", 1)
            .await
            .unwrap_or(false);
        let sick = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user.id, None).await;
        if sick.iter().any(|d| d == "chlamydia") && !has_condom {
            let _ = bot
                .send_html(
                    chat_id,
                    "🦠 <b>Хламидиоз</b>: Партнер шарахается от тебя. Никаких обнимашек, поцелуев и укусов, пока не вылечишься!",
                )
                .await;
            return true;
        }
        if user.id == target.id {
            let _ = bot.send_html(chat_id, "Вы не можете применить это к себе.").await;
            return true;
        }
        if target.is_bot {
            let _ = bot.send_html(chat_id, "Боты не чувствуют эмоций 🤖.").await;
            return true;
        }
        let mut action_text = tpl
            .replace("{user}", &escape_html(&user.full_name()))
            .replace("{target}", &escape_html(&target.full_name()));
        if has_condom {
            action_text.push_str("\n🎈 <i>Был использован презерватив для безопасности контакта.</i>");
        }
        let out = get_glitch_text(&state.db, &state.cache, &action_text).await;
        let _ = bot.send_html(chat_id, out).await;
        return true;
    }

    if is_karma_trigger(&lower) {
        let chat_id = message.chat.id;
        if user.id == target.id {
            let _ = bot
                .send_html(chat_id, "Нельзя повысить репутацию самому себе.")
                .await;
            return true;
        }
        if target.is_bot {
            return true;
        }
        let target_name = escape_html(&target.full_name());
        if let Ok(t_data) = state
            .user_mgr
            .get_user_data(chat_id, target.id, Some(&target_name), target.username.as_deref())
            .await
        {
            let new_rep = t_data.get("reputation").and_then(|v| v.as_i64()).unwrap_or(0) + 1;
            let _ = state
                .user_mgr
                .update_user_field(chat_id, target.id, "reputation", json!(new_rep))
                .await;
            let _ = bot
                .send_html(
                    chat_id,
                    format!("📈 Уважение пользователя <b>{target_name}</b> повышено! (Репутация: {new_rep})"),
                )
                .await;
        }
        return true;
    }
    false
}

// ══════════════════════ ТАКТИЧЕСКИЕ ДУЭЛИ ══════════════════════
pub async fn cmd_duel(state: &Arc<AppState>, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Ответьте на сообщение ковбоя, которому хотите бросить вызов.")
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };
    if user.id == target.id || target.is_bot {
        let _ = bot
            .send_html(chat_id, "В этом салуне с такими не стреляются.")
            .await;
        return;
    }

    let Some(bet_str) = raw_args.split_whitespace().last() else {
        let _ = bot
            .send_html(chat_id, "Укажите ставку для дуэли: <code>Вызвать на дуэль 1000</code>")
            .await;
        return;
    };
    let Ok(bet) = bet_str.parse::<i64>() else {
        let _ = bot
            .send_html(chat_id, "Укажите ставку для дуэли: <code>Вызвать на дуэль 1000</code>")
            .await;
        return;
    };
    if bet <= 0 {
        return;
    }

    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, user.id, None, None).await else { return };
    if u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) < bet {
        let _ = bot
            .send_html(chat_id, "В ваших карманах пусто для такой ставки.")
            .await;
        return;
    }

    let duel_id = format!("{:010x}", (now_secs() * 1_000_000.0) as u64 & 0xffff_ffff_ff);
    let p_name = escape_html(&user.full_name());
    let t_name = escape_html(&target.full_name());

    state.active_duels.insert(
        duel_id.clone(),
        TacticalDuel {
            active: false,
            bet,
            proposer_id: user.id,
            target_id: target.id,
            proposer_name: p_name.clone(),
            target_name: t_name.clone(),
            p1: DuelPlayer {
                id: user.id,
                name: p_name.clone(),
                acc: 10,
                cover: false,
            },
            p2: DuelPlayer {
                id: target.id,
                name: t_name.clone(),
                acc: 10,
                cover: false,
            },
            turn: user.id,
            timestamp: now_secs(),
        },
    );

    let st_clone = Arc::clone(state);
    let d_clone = duel_id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(300)).await;
        if let Some(entry) = st_clone.active_duels.get(&d_clone) {
            if !entry.active {
                drop(entry);
                st_clone.active_duels.remove(&d_clone);
            }
        }
    });

    let kb = InlineKeyboardBuilder::new()
        .button("Принять вызов 🔫", format!("duelinv_yes_{duel_id}"))
        .button("Струсить 🏃", format!("duelinv_no_{duel_id}"))
        .adjust(2)
        .as_markup();

    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "🌵 <b>Солнце в зените, пыль под сапогами...</b>\n\n\
                     Ковбой <b>{p_name}</b> бросает вызов <b>{t_name}</b>.\n\
                     Ставка в этом жестоком споре: <b>{bet}</b> сыроежек.\n\n\
                     <i>Рука на кобуре. Время покажет, кто из вас быстрее.</i>"
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

fn duel_kb(duel_id: &str) -> kazik_tg::InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button("🎯 Прищуриться", format!("tduel_{duel_id}_aim"))
        .button("💥 Спустить курок", format!("tduel_{duel_id}_shoot"))
        .button("💨 Бросить пыль в глаза", format!("tduel_{duel_id}_distract"))
        .button("🛡 За бочку", format!("tduel_{duel_id}_cover"))
        .adjust(2)
        .as_markup()
}

fn format_duel_board(duel: &TacticalDuel, action_text: &str) -> String {
    let turn_name = if duel.turn == duel.p1.id {
        &duel.p1.name
    } else {
        &duel.p2.name
    };
    let p1_cov = if duel.p1.cover { "🛡 Прячется за бочкой" } else { "" };
    let p2_cov = if duel.p2.cover { "🛡 Прячется за бочкой" } else { "" };
    let act_line = if action_text.is_empty() {
        String::new()
    } else {
        format!("📜 <i>{action_text}</i>\n\n")
    };
    format!(
        "🌵 <b>КРОВАВАЯ ДУЭЛЬ</b> 🌵\n\n\
         💰 <b>Куш:</b> {}\n\n\
         🤠 <b>{}</b>\nМеткость: {}% {p1_cov}\n\n\
         🤠 <b>{}</b>\nМеткость: {}% {p2_cov}\n\n\
         {act_line}⏳ Свинец полетит по команде: <b>{turn_name}</b>",
        duel.bet * 2,
        duel.p1.name,
        duel.p1.acc,
        duel.p2.name,
        duel.p2.acc,
    )
}

pub async fn cb_duel_inv(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    if parts.len() < 3 {
        return;
    }
    let action = parts[1];
    let duel_id = parts[2];

    let Some(mut duel) = state.active_duels.get(duel_id).map(|e| e.value().clone()) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Эта история уже стала местной легендой и больше не актуальна."), true)
            .await;
        return;
    };
    if duel.active {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Дуэль уже идет полным ходом или завершена."), true)
            .await;
        return;
    }
    if cb.from.id != duel.target_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Этот вызов брошен не вам, постойте в сторонке."), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;

    if action == "no" {
        state.active_duels.remove(duel_id);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                format!("🏃 <b>{}</b> бросил шляпу в пыль и сбежал от дуэли под свист толпы.", duel.target_name),
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    let r1 = state.user_mgr.update_user_balance(chat_id, duel.proposer_id, -duel.bet, Some(0)).await;
    if !matches!(r1, Ok(Some(_))) {
        state.active_duels.remove(duel_id);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ У зачинщика дуэли недостаточно средств. Дуэль отменяется.",
            ))
            .await;
        return;
    }
    let r2 = state.user_mgr.update_user_balance(chat_id, duel.target_id, -duel.bet, Some(0)).await;
    if !matches!(r2, Ok(Some(_))) {
        let _ = state.user_mgr.update_user_balance(chat_id, duel.proposer_id, duel.bet, None).await;
        state.active_duels.remove(duel_id);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ У защитника дуэли недостаточно средств. Дуэль отменяется.",
            ))
            .await;
        return;
    }

    duel.active = true;
    duel.turn = duel.proposer_id;
    let board = format_duel_board(&duel, "");
    state.active_duels.insert(duel_id.to_string(), duel);
    let _ = bot
        .edit_message_text(
            EditMessageTextParams::new(chat_id, msg.message_id, board).markup(Some(duel_kb(duel_id))),
        )
        .await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cb_tactical_duel(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    if parts.len() < 3 {
        return;
    }
    let duel_id = parts[1];
    let action = parts[2];

    let Some(mut duel) = state.active_duels.get(duel_id).map(|e| e.value().clone()) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Дуэль завершена или не найдена."), true)
            .await;
        return;
    };
    if !duel.active {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Один уже мертв. Дуэль окончена."), true)
            .await;
        return;
    }
    if duel.turn != cb.from.id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Спрячь револьвер. Не твой ход!"), true)
            .await;
        return;
    }

    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let is_p1 = cb.from.id == duel.p1.id;

    let action_text: String;
    {
        let (me, enemy) = if is_p1 {
            (&mut duel.p1, &mut duel.p2)
        } else {
            (&mut duel.p2, &mut duel.p1)
        };
        me.cover = false;

        match action {
            "aim" => {
                me.acc = (me.acc + 35).min(100);
                action_text = format!(
                    "{} прищуривает глаз, выцеливая жертву. Шанс попасть: {}%.",
                    me.name, me.acc
                );
            }
            "cover" => {
                me.cover = true;
                action_text = format!(
                    "{} перекатывается за старую деревянную бочку! В него не попасть.",
                    me.name
                );
            }
            "distract" => {
                enemy.acc = 10;
                action_text = format!(
                    "{} пинает сапогом песок в глаза противнику! {} ослеплен (меткость 10%).",
                    me.name, enemy.name
                );
            }
            "shoot" => {
                let is_me_creator = me.id == state.config.creator_id || state.config.creator_ids.contains(&me.id);
                let is_enemy_creator = enemy.id == state.config.creator_id || state.config.creator_ids.contains(&enemy.id);
                let sick = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, me.id, None).await;
                if sick.iter().any(|d| d == "mycoplasmosis") {
                    me.acc = 0;
                }
                let mut roll = { rand::thread_rng().gen_range(1..=100) };
                if is_me_creator {
                    roll = 0;
                    enemy.cover = false;
                } else if is_enemy_creator {
                    roll = 101;
                }

                if enemy.cover {
                    action_text = format!(
                        "💥 Грохот выстрела! Но пуля {} лишь пробила бочку, за которой спрятался враг. Промах! (меткость снова 10%).",
                        me.name
                    );
                    me.acc = 10;
                } else if roll <= me.acc {
                    let tax_percent = state.tax_cache.get_global_tax(&state.db).await;
                    let pool = duel.bet * 2;
                    let tax_amount = (pool as f64 * (tax_percent as f64 / 100.0)) as i64;
                    let win_amount = pool - tax_amount;
                    let _ = state.user_mgr.update_user_balance(chat_id, me.id, win_amount, None).await;

                    let mut text = format!(
                        "💥 <b>СМЕРТЕЛЬНЫЙ ВЫСТРЕЛ!</b> 💥\n\n\
                         🎯 <b>{}</b> нажимает на курок (шанс был {}%). В яблочко!\n\
                         ☠️ <b>{}</b> хватается за грудь и падает в дорожную пыль замертво.\n\n\
                         🏆 Победитель <b>{}</b> забирает <b>{win_amount}</b> сыроежек!",
                        me.name, me.acc, enemy.name, me.name
                    );
                    if tax_amount > 0 {
                        text.push_str(&format!("\n<i>(Гробовщик забирает свои {tax_amount} монет)</i>"));
                    }
                    state.active_duels.remove(duel_id);
                    let _ = bot
                        .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, text))
                        .await;
                    let _ = bot.answer_callback_query(&cb.id, None, false).await;
                    return;
                } else {
                    action_text = format!(
                        "💥 {} спускает курок (шанс {}%)... Щелчок, осечка, мимо! (меткость снова 10%).",
                        me.name, me.acc
                    );
                    me.acc = 10;
                }
            }
            _ => {
                action_text = String::new();
            }
        }
    }

    duel.turn = if is_p1 { duel.p2.id } else { duel.p1.id };
    let board = format_duel_board(&duel, &action_text);
    state.active_duels.insert(duel_id.to_string(), duel);
    let _ = bot
        .edit_message_text(
            EditMessageTextParams::new(chat_id, msg.message_id, board).markup(Some(duel_kb(duel_id))),
        )
        .await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

// ══════════════════════ КЛАНЫ ══════════════════════
fn get_clan_lock(state: &AppState, chat_id: i64, clan_name: &str) -> Arc<Mutex<()>> {
    state
        .clan_locks
        .entry((chat_id, clan_name.trim().to_lowercase()))
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn clan_doc_path(chat_id: i64, clan_name: &str) -> String {
    format!("chats/{chat_id}/clans/{clan_name}")
}

fn i64_vec(val: Option<&Value>) -> Vec<i64> {
    val.and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default()
}

pub async fn cmd_clan(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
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
    let clan_name_opt = data
        .get("clan")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let mut split = raw_args.trim().splitn(2, char::is_whitespace);
    let action_raw = split.next().unwrap_or("");
    let rest = split.next().map(str::trim).unwrap_or("");
    let mut action = if action_raw.is_empty() {
        "info".to_string()
    } else {
        action_raw.to_lowercase()
    };

    if action == "help" {
        let _ = bot
            .send_html(
                chat_id,
                "🛡 <b>Управление кланом:</b>\n\
                 <code>/clan create [Название]</code> — создать клан (50к сыроежек)\n\
                 <code>/clan rename [Новое Название]</code> — переименовать клан (лидер) (также <code>клан сменить название</code>)\n\
                 <code>/clan invite [reply]</code> — пригласить в клан\n\
                 <code>/clan kick [reply]</code> — выгнать из клана (лидер/заместитель)\n\
                 <code>/clan leave</code> — выйти из клана\n\
                 <code>/clan promote [reply]</code> — назначить Заместителем (лидер)\n\
                 <code>/clan demote [reply]</code> — разжаловать Заместителя (лидер)\n\
                 <code>/clan transfer [reply]</code> — передать лидерство (лидер)\n\
                 <code>/clan disband</code> — распустить клан (лидер)\n\
                 <code>/clan deposit [сумма]</code> — положить в казну\n\
                 <code>/clan withdraw [сумма]</code> — снять из казны (лидер)\n\
                 <code>/clan raid [клан]</code> — совершить набег на другой клан\n\
                 <code>/clan list</code> — список всех кланов чата\n\
                 <code>/clan info</code> — детальная информация о клане",
            )
            .await;
        return;
    }

    if action == "info" || action == "status" {
        if let Some(cname) = &clan_name_opt {
            let Ok(Some(c_data)) = state.db.get_doc(&clan_doc_path(chat_id, cname)).await else {
                let _ = state.user_mgr.update_user_field(chat_id, user_id, "clan", Value::Null).await;
                let _ = bot.send_html(chat_id, "Ваш клан больше не существует.").await;
                return;
            };
            let leader_id = c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let leader_name = state
                .user_mgr
                .get_user_data(chat_id, leader_id, None, None)
                .await
                .ok()
                .and_then(|d| d.get("full_name").and_then(|v| v.as_str()).map(ToString::to_string))
                .unwrap_or_else(|| "Неизвестно".into());
            let members = i64_vec(c_data.get("members"));
            let deputies = i64_vec(c_data.get("deputy_ids"));
            let mut m_lines = Vec::new();
            for m_id in &members {
                let m_name = state
                    .user_mgr
                    .get_user_data(chat_id, *m_id, None, None)
                    .await
                    .ok()
                    .and_then(|d| d.get("full_name").and_then(|v| v.as_str()).map(ToString::to_string))
                    .unwrap_or_else(|| "Игрок".into());
                let role = if *m_id == leader_id {
                    "👑 Лидер"
                } else if deputies.contains(m_id) {
                    "⭐ Заместитель"
                } else {
                    "👤 Участник"
                };
                m_lines.push(format!("- <b>{}</b> ({role})", escape_html(&m_name)));
            }
            let treasury = c_data.get("treasury").and_then(|v| v.as_i64()).unwrap_or(0);
            let _ = bot
                .send_html(
                    chat_id,
                    format!(
                        "🛡 <b>Клан: {}</b>\n\n\
                         👑 <b>Лидер:</b> {}\n\
                         💰 <b>Казна:</b> {treasury} сыроежек\n\
                         👥 <b>Состав ({}):</b>\n{}\n\n\
                         💡 <i>Используйте <code>/clan help</code>, чтобы посмотреть доступные команды управления кланом.</i>",
                        escape_html(cname),
                        escape_html(&leader_name),
                        members.len(),
                        m_lines.join("\n"),
                    ),
                )
                .await;
            return;
        }
        action = "list".into();
    }

    if action == "list" {
        let docs = state
            .db
            .list_collection(&format!("chats/{chat_id}/clans"))
            .await
            .unwrap_or_default();
        if docs.is_empty() {
            let _ = bot
                .send_html(
                    chat_id,
                    "🛡 В этом чате пока нет ни одного клана!\n\nВы можете создать свой клан, написав:\n<code>/clan create [Название]</code> — создать (50к сыроежек)",
                )
                .await;
            return;
        }
        let mut lines = Vec::new();
        for (c_name, c_data) in docs {
            let lid = c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let l_name = state
                .user_mgr
                .get_user_data(chat_id, lid, None, None)
                .await
                .ok()
                .and_then(|d| d.get("full_name").and_then(|v| v.as_str()).map(ToString::to_string))
                .unwrap_or_else(|| "Неизвестно".into());
            let m_cnt = i64_vec(c_data.get("members")).len();
            let treas = c_data.get("treasury").and_then(|v| v.as_i64()).unwrap_or(0);
            lines.push(format!(
                "- <b>{}</b> (Лидер: <i>{}</i>, Участников: {m_cnt}, Казна: {treas})",
                escape_html(&c_name),
                escape_html(&l_name),
            ));
        }
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "🛡 <b>Список кланов чата:</b>\n\n{}\n\n💡 <i>Используйте <code>/clan create [Название]</code>, чтобы создать свой клан (50к сыроежек).</i>",
                    lines.join("\n")
                ),
            )
            .await;
        return;
    }

    if action == "create" {
        if clan_name_opt.is_some() {
            let _ = bot.send_html(chat_id, "Вы уже состоите в клане.").await;
            return;
        }
        if rest.is_empty() {
            let _ = bot.send_html(chat_id, "Укажите название: <code>/clan create Название</code>").await;
            return;
        }
        let new_clan = rest.to_string();
        if new_clan.len() > 64 || new_clan.contains('/') || new_clan.contains('\\') || new_clan.contains("..") {
            let _ = bot.send_html(chat_id, "❌ Недопустимое название клана.").await;
            return;
        }
        let lock = get_clan_lock(state, chat_id, &new_clan);
        let _cg = lock.lock().await;
        if state
            .db
            .get_doc(&clan_doc_path(chat_id, &new_clan))
            .await
            .ok()
            .flatten()
            .is_some()
        {
            drop(_cg);
            let _ = bot.send_html(chat_id, "Клан с таким названием уже существует.").await;
            return;
        }
        if !matches!(
            state.user_mgr.update_user_balance(chat_id, user_id, -50_000, Some(0)).await,
            Ok(Some(_))
        ) {
            drop(_cg);
            let _ = bot.send_html(chat_id, "Для создания клана нужно 50.000 сыроежек.").await;
            return;
        }
        let _ = state
            .db
            .set_doc(
                &clan_doc_path(chat_id, &new_clan),
                json!({
                    "leader_id": user_id,
                    "deputy_ids": [],
                    "treasury": 0,
                    "members": [user_id]
                }),
                false,
            )
            .await;
        let _ = state
            .user_mgr
            .update_user_field(chat_id, user_id, "clan", json!(new_clan))
            .await;
        let _ = bot
            .send_html(chat_id, format!("🛡 Клан <b>{}</b> успешно создан!", escape_html(&new_clan)))
            .await;
        return;
    }

    let Some(clan_name) = clan_name_opt else {
        if matches!(
            action.as_str(),
            "invite" | "promote" | "demote" | "disband" | "transfer" | "rename" | "name"
                | "переименовать" | "название" | "имя" | "сменить" | "изменить" | "ренейм"
                | "rename_clan" | "raid" | "attack"
        ) {
            let _ = bot.send_html(chat_id, "Вы не состоите в клане.").await;
        }
        return;
    };

    match action.as_str() {
        "invite" => {
            let Some(reply) = &message.reply_to_message else {
                let _ = bot.send_html(chat_id, "Сделайте реплай на человека.").await;
                return;
            };
            let Some(target) = &reply.from else { return };
            if target.id == user_id || target.is_bot {
                return;
            }
            let Ok(Some(c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await else {
                return;
            };
            let leader_id = c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let deps = i64_vec(c_data.get("deputy_ids"));
            if user_id != leader_id && !deps.contains(&user_id) {
                let _ = bot
                    .send_html(chat_id, "Приглашать могут только Лидер и Заместители.")
                    .await;
                return;
            }
            let Ok(t_data) = state.user_mgr.get_user_data(chat_id, target.id, None, None).await else { return };
            if t_data.get("clan").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty()) {
                let _ = bot.send_html(chat_id, "Пользователь уже в клане.").await;
                return;
            }
            let invite_id = format!("{:012x}", (now_secs() * 1_000_000.0) as u64 & 0xffff_ffff_ffff);
            state.active_clan_invites.insert(
                invite_id.clone(),
                ClanInvite {
                    target: target.id,
                    clan_name: clan_name.clone(),
                },
            );
            let kb = InlineKeyboardBuilder::new()
                .button("Вступить 🛡", format!("claninv_yes_{invite_id}"))
                .button("Отказаться ❌", format!("claninv_no_{invite_id}"))
                .adjust(2)
                .as_markup();
            let _ = bot
                .send_message(
                    SendMessageParams::new(
                        chat_id,
                        format!(
                            "🛡 <b>Приглашение в клан!</b>\n\nПользователь <b>{full_name}</b> приглашает <b>{}</b> вступить в ряды клана <b>{}</b>.\n\nСогласны?",
                            escape_html(&target.full_name()),
                            escape_html(&clan_name),
                        ),
                    )
                    .markup(Some(kb)),
                )
                .await;
        }
        "kick" => {
            let Some(reply) = &message.reply_to_message else { return };
            let Some(target) = &reply.from else { return };
            let Ok(Some(mut c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await else { return };
            let leader_id = c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let mut deps = i64_vec(c_data.get("deputy_ids"));
            if user_id != leader_id && !deps.contains(&user_id) {
                let _ = bot.send_html(chat_id, "Выгонять участников могут только Лидер и Заместители.").await;
                return;
            }
            if target.id == leader_id {
                let _ = bot.send_html(chat_id, "Нельзя кикнуть лидера.").await;
                return;
            }
            if deps.contains(&user_id) && deps.contains(&target.id) {
                let _ = bot.send_html(chat_id, "Заместитель не может кикнуть другого Заместителя.").await;
                return;
            }
            let mut members = i64_vec(c_data.get("members"));
            if members.contains(&target.id) {
                members.retain(|x| *x != target.id);
                deps.retain(|x| *x != target.id);
                c_data["members"] = json!(members);
                c_data["deputy_ids"] = json!(deps);
                let _ = state.db.set_doc(&clan_doc_path(chat_id, &clan_name), c_data, true).await;
                let _ = state.user_mgr.update_user_field(chat_id, target.id, "clan", Value::Null).await;
                let _ = bot.send_html(chat_id, "Пользователь изгнан из клана.").await;
            }
        }
        "leave" => {
            let Ok(Some(mut c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await else { return };
            let leader_id = c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
            if user_id == leader_id {
                let _ = bot
                    .send_html(
                        chat_id,
                        "Лидер не может просто так покинуть клан. Передайте лидерство (<code>/clan transfer [reply]</code>) или распустите клан (<code>/clan disband</code>).",
                    )
                    .await;
                return;
            }
            let mut members = i64_vec(c_data.get("members"));
            if members.contains(&user_id) {
                members.retain(|x| *x != user_id);
                let mut deps = i64_vec(c_data.get("deputy_ids"));
                deps.retain(|x| *x != user_id);
                c_data["members"] = json!(members);
                c_data["deputy_ids"] = json!(deps);
                let _ = state.db.set_doc(&clan_doc_path(chat_id, &clan_name), c_data, true).await;
                let _ = state.user_mgr.update_user_field(chat_id, user_id, "clan", Value::Null).await;
                let _ = bot.send_html(chat_id, "Вы покинули клан.").await;
            }
        }
        "promote" => {
            let Some(reply) = &message.reply_to_message else {
                let _ = bot.send_html(chat_id, "Сделайте реплай на человека, которого хотите повысить.").await;
                return;
            };
            let Some(target) = &reply.from else { return };
            let Ok(Some(mut c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await else { return };
            if user_id != c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0) {
                let _ = bot.send_html(chat_id, "Повышать участников до Заместителей может только Лидер.").await;
                return;
            }
            if !i64_vec(c_data.get("members")).contains(&target.id) {
                let _ = bot.send_html(chat_id, "Этот игрок не состоит в вашем клане.").await;
                return;
            }
            if target.id == user_id {
                let _ = bot.send_html(chat_id, "Вы не можете повысить самого себя.").await;
                return;
            }
            let mut deps = i64_vec(c_data.get("deputy_ids"));
            if deps.contains(&target.id) {
                let _ = bot.send_html(chat_id, "Этот игрок уже является Заместителем.").await;
                return;
            }
            deps.push(target.id);
            c_data["deputy_ids"] = json!(deps);
            let _ = state.db.set_doc(&clan_doc_path(chat_id, &clan_name), c_data, true).await;
            let _ = bot
                .send_html(
                    chat_id,
                    format!(
                        "⭐ Игрок <b>{}</b> успешно назначен Заместителем клана!",
                        escape_html(&target.full_name())
                    ),
                )
                .await;
        }
        "demote" => {
            let Some(reply) = &message.reply_to_message else {
                let _ = bot.send_html(chat_id, "Сделайте реплай на человека, которого хотите разжаловать.").await;
                return;
            };
            let Some(target) = &reply.from else { return };
            let Ok(Some(mut c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await else { return };
            if user_id != c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0) {
                let _ = bot.send_html(chat_id, "Разжаловать заместителей может только Лидер.").await;
                return;
            }
            let mut deps = i64_vec(c_data.get("deputy_ids"));
            if !deps.contains(&target.id) {
                let _ = bot.send_html(chat_id, "Этот игрок не является Заместителем.").await;
                return;
            }
            deps.retain(|x| *x != target.id);
            c_data["deputy_ids"] = json!(deps);
            let _ = state.db.set_doc(&clan_doc_path(chat_id, &clan_name), c_data, true).await;
            let _ = bot
                .send_html(
                    chat_id,
                    format!(
                        "👤 Игрок <b>{}</b> разжалован до обычного Участника.",
                        escape_html(&target.full_name())
                    ),
                )
                .await;
        }
        "disband" => {
            let Ok(Some(c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await else { return };
            if user_id != c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0) {
                let _ = bot.send_html(chat_id, "Распустить клан может только Лидер.").await;
                return;
            }
            for m_id in i64_vec(c_data.get("members")) {
                let _ = state.user_mgr.update_user_field(chat_id, m_id, "clan", Value::Null).await;
            }
            let _ = state.db.delete_doc(&clan_doc_path(chat_id, &clan_name)).await;
            let _ = bot
                .send_html(
                    chat_id,
                    format!("💥 Клан <b>{}</b> был распущен Лидером!", escape_html(&clan_name)),
                )
                .await;
        }
        "transfer" => {
            let Some(reply) = &message.reply_to_message else {
                let _ = bot.send_html(chat_id, "Сделайте реплай на человека, которому хотите передать лидерство.").await;
                return;
            };
            let Some(target) = &reply.from else { return };
            let Ok(Some(mut c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await else { return };
            if user_id != c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0) {
                let _ = bot.send_html(chat_id, "Передать лидерство может только Лидер.").await;
                return;
            }
            if !i64_vec(c_data.get("members")).contains(&target.id) {
                let _ = bot.send_html(chat_id, "Этот игрок не состоит в вашем клане.").await;
                return;
            }
            if target.id == user_id {
                let _ = bot.send_html(chat_id, "Вы уже являетесь Лидером.").await;
                return;
            }
            let mut deps = i64_vec(c_data.get("deputy_ids"));
            deps.retain(|x| *x != target.id);
            c_data["leader_id"] = json!(target.id);
            c_data["deputy_ids"] = json!(deps);
            let _ = state.db.set_doc(&clan_doc_path(chat_id, &clan_name), c_data, true).await;
            let _ = bot
                .send_html(
                    chat_id,
                    format!(
                        "👑 Лидерство клана <b>{}</b> успешно передано ковбою <b>{}</b>!",
                        escape_html(&clan_name),
                        escape_html(&target.full_name()),
                    ),
                )
                .await;
        }
        "rename" | "name" | "переименовать" | "название" | "имя" | "сменить" | "изменить"
        | "ренейм" | "rename_clan" => {
            let mut new_name = rest.trim().to_string();
            for prefix in ["название ", "имя ", "name "] {
                if new_name.to_lowercase().starts_with(prefix) {
                    new_name = new_name[prefix.len()..].trim().to_string();
                    break;
                }
            }
            if new_name.is_empty() {
                let _ = bot
                    .send_html(
                        chat_id,
                        "Укажите новое название клана:\n<code>/clan rename [Новое Название]</code> или <code>клан сменить название [Новое Название]</code>",
                    )
                    .await;
                return;
            }
            let len = new_name.chars().count();
            if !(2..=30).contains(&len) {
                let _ = bot.send_html(chat_id, "Длина названия клана должна быть от 2 до 30 символов.").await;
                return;
            }
            if new_name == clan_name {
                let _ = bot.send_html(chat_id, "Новое название совпадает с текущим.").await;
                return;
            }
            let Ok(Some(mut c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await else {
                let _ = state.user_mgr.update_user_field(chat_id, user_id, "clan", Value::Null).await;
                let _ = bot.send_html(chat_id, "Ваш клан больше не существует.").await;
                return;
            };
            if user_id != c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0) {
                let _ = bot.send_html(chat_id, "Переименовать клан может только Лидер.").await;
                return;
            }
            if state.db.get_doc(&clan_doc_path(chat_id, &new_name)).await.ok().flatten().is_some() {
                let _ = bot.send_html(chat_id, "Клан с таким названием уже существует!").await;
                return;
            }
            let members = i64_vec(c_data.get("members"));
            c_data["name"] = json!(new_name);
            let _ = state.db.set_doc(&clan_doc_path(chat_id, &new_name), c_data, false).await;
            for m_id in members {
                let _ = state.user_mgr.update_user_field(chat_id, m_id, "clan", json!(new_name)).await;
            }
            let _ = state.db.delete_doc(&clan_doc_path(chat_id, &clan_name)).await;
            for mut entry in state.active_clan_invites.iter_mut() {
                if entry.clan_name == clan_name {
                    entry.clan_name = new_name.clone();
                }
            }
            let _ = bot
                .send_html(
                    chat_id,
                    format!(
                        "✏️ Клан <b>{}</b> успешно переименован в <b>{}</b>!",
                        escape_html(&clan_name),
                        escape_html(&new_name),
                    ),
                )
                .await;
        }
        "deposit" => {
            if rest.is_empty() {
                let _ = bot.send_html(chat_id, "Укажите сумму или 'all'.").await;
                return;
            }
            let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
            let amt = if matches!(rest.to_lowercase().as_str(), "all" | "всё" | "все") {
                bal
            } else if let Ok(n) = rest.parse::<i64>() {
                n
            } else {
                let _ = bot.send_html(chat_id, "Сумма должна быть числом или 'all'.").await;
                return;
            };
            if amt <= 0 {
                return;
            }
            let lock = get_clan_lock(state, chat_id, &clan_name);
            let _g = lock.lock().await;
            if !matches!(state.user_mgr.update_user_balance(chat_id, user_id, -amt, Some(0)).await, Ok(Some(_))) {
                let _ = bot.send_html(chat_id, "Недостаточно средств.").await;
                return;
            }
            if let Ok(Some(mut c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await {
                let prev_t = c_data.get("treasury").and_then(|v| v.as_i64()).unwrap_or(0);
                let new_t = prev_t.saturating_add(amt);
                c_data["treasury"] = json!(new_t);
                let _ = state.db.set_doc(&clan_doc_path(chat_id, &clan_name), c_data, true).await;
                let _ = bot
                    .send_html(
                        chat_id,
                        format!("💰 Вы пожертвовали <b>{amt}</b> в казну клана. Баланс казны: {new_t}."),
                    )
                    .await;
            }
        }
        "withdraw" => {
            let lock = get_clan_lock(state, chat_id, &clan_name);
            let _g = lock.lock().await;
            let Ok(Some(mut c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await else { return };
            if user_id != c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0) {
                let _ = bot.send_html(chat_id, "Снимать может только Лидер.").await;
                return;
            }
            if rest.is_empty() {
                let _ = bot.send_html(chat_id, "Укажите сумму или 'all'.").await;
                return;
            }
            let treasury = c_data.get("treasury").and_then(|v| v.as_i64()).unwrap_or(0);
            let amt = if matches!(rest.to_lowercase().as_str(), "all" | "всё" | "все") {
                treasury
            } else if let Ok(n) = rest.parse::<i64>() {
                n
            } else {
                let _ = bot.send_html(chat_id, "Сумма должна быть числом или 'all'.").await;
                return;
            };
            if amt <= 0 {
                return;
            }
            if treasury < amt {
                let _ = bot
                    .send_html(chat_id, format!("В казне недостаточно средств (Доступно: {treasury})."))
                    .await;
                return;
            }
            let base_tax = state.tax_cache.get_global_tax(&state.db).await;
            let neg_lvl = data
                .get("skills")
                .and_then(|s| s.get("negotiation"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let pet_id = data.get("pet").and_then(|p| p.get("id")).and_then(|v| v.as_str());
            let mut tax_pct = calculate_progressive_tax(
                &state.cache,
                data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0),
                base_tax,
                neg_lvl,
                pet_id,
            );
            let sick = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data)).await;
            if sick.iter().any(|d| d == "cytomegalovirus") {
                tax_pct = (tax_pct * 2).min(90);
            }
            let tax_amt = (amt as f64 * (tax_pct as f64 / 100.0)) as i64;
            let net_amt = amt - tax_amt;

            let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
            let u_lock = state.user_mgr.get_user_lock(eff_cid, user_id);
            let _ug = u_lock.lock().await;
            let Ok(mut u_data) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
                return;
            };
            let cur_bal = u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
            let Some(new_bal) = cur_bal.checked_add(net_amt) else {
                drop(_ug);
                drop(_g);
                let _ = bot.send_html(chat_id, "❌ Переполнение баланса.").await;
                return;
            };

            c_data["treasury"] = json!(treasury - amt);
            let _ = state.db.set_doc(&clan_doc_path(chat_id, &clan_name), c_data, true).await;

            u_data["balance"] = json!(new_bal);
            record_unsettled_transfer(&mut u_data, net_amt);
            state.user_mgr.set_in_cache(eff_cid, user_id, u_data).await;
            state.user_mgr.mark_dirty(eff_cid, user_id);
            drop(_ug);
            drop(_g);
            let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
            let _ = bot
                .send_html(
                    chat_id,
                    format!("💸 Вы сняли <b>{amt}</b> из казны. Удержан налог {tax_amt}. На руки получено: {net_amt}."),
                )
                .await;
        }
        "raid" | "attack" => {
            let Ok(Some(mut c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &clan_name)).await else { return };
            let leader_id = c_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let deps = i64_vec(c_data.get("deputy_ids"));
            if user_id != leader_id && !deps.contains(&user_id) {
                let _ = bot.send_html(chat_id, "Организовывать набеги могут только Лидер и Заместители.").await;
                return;
            }
            if rest.is_empty() {
                let _ = bot.send_html(chat_id, "Укажите клан для нападения: <code>/clan raid [Название]</code>").await;
                return;
            }
            let target_clan = rest.to_string();
            if target_clan.to_lowercase() == clan_name.to_lowercase() {
                let _ = bot.send_html(chat_id, "Нельзя напасть на свой же клан.").await;
                return;
            }
            let Ok(Some(mut t_data)) = state.db.get_doc(&clan_doc_path(chat_id, &target_clan)).await else {
                let _ = bot.send_html(chat_id, "Вражеский клан не найден.").await;
                return;
            };
            let my_treasury = c_data.get("treasury").and_then(|v| v.as_i64()).unwrap_or(0);
            let t_treasury = t_data.get("treasury").and_then(|v| v.as_i64()).unwrap_or(0);
            if my_treasury < 1000 {
                let _ = bot.send_html(chat_id, "В вашей казне должно быть минимум 1000 сыроежек для организации набега.").await;
                return;
            }
            if t_treasury < 1000 {
                let _ = bot.send_html(chat_id, "У вражеского клана слишком бедная казна (меньше 1000), набег не имеет смысла.").await;
                return;
            }
            let raid_key = format!("{chat_id}_{clan_name}");
            let now = now_secs();
            if let Some(last) = state.active_clan_raids.get(&raid_key) {
                if now - *last < 3600.0 {
                    let rem = (3600 - (now - *last) as i64) / 60;
                    let _ = bot.send_html(chat_id, format!("Ваши бойцы устали. Следующий набег возможен через {rem} мин.")).await;
                    return;
                }
            }
            state.active_clan_raids.insert(raid_key, now);

            let my_members = i64_vec(c_data.get("members")).len() as i64;
            let t_members = i64_vec(t_data.get("members")).len() as i64;
            let chance = (50 + (my_members - t_members) * 5).clamp(10, 90);
            let t_leader = t_data.get("leader_id").and_then(|v| v.as_i64()).unwrap_or(0);
            let is_att_creator = leader_id == state.config.creator_id || state.config.creator_ids.contains(&leader_id);
            let is_def_creator = t_leader == state.config.creator_id || state.config.creator_ids.contains(&t_leader);

            let (roll, pct) = {
                let mut rng = rand::thread_rng();
                (rng.gen_range(1..=100), rng.gen_range(10..=25) as f64 / 100.0)
            };
            let success = if is_att_creator {
                true
            } else if is_def_creator {
                false
            } else {
                roll <= chance
            };

            if success {
                let stolen = (t_treasury as f64 * pct) as i64;
                t_data["treasury"] = json!(t_treasury - stolen);
                c_data["treasury"] = json!(my_treasury + stolen);
                let _ = state.db.set_doc(&clan_doc_path(chat_id, &target_clan), t_data, true).await;
                let _ = state.db.set_doc(&clan_doc_path(chat_id, &clan_name), c_data, true).await;
                let _ = bot
                    .send_html(
                        chat_id,
                        format!(
                            "⚔️ <b>УСПЕШНЫЙ НАБЕГ!</b>\n\n\
                             Ваш клан <b>{}</b> внезапно атаковал клан <b>{}</b>.\n\
                             Защитники были застигнуты врасплох!\n\n\
                             Вы разграбили вражескую казну и украли <b>{stolen}</b> сыроежек! 💰",
                            escape_html(&clan_name),
                            escape_html(&target_clan),
                        ),
                    )
                    .await;
            } else {
                let lost = (my_treasury as f64 * pct) as i64;
                c_data["treasury"] = json!(my_treasury - lost);
                let _ = state.db.set_doc(&clan_doc_path(chat_id, &clan_name), c_data, true).await;
                let txt = if is_def_creator {
                    format!(
                        "🛡 <b>ПРОВАЛ НАБЕГА!</b>\n\n\
                         Вы попытались напасть на клан Создателя <b>{}</b>, но получили по лицу от админской мощи! 💥\n\
                         В панике ваши бойцы бросили <b>{lost}</b> сыроежек. 📉",
                        escape_html(&target_clan)
                    )
                } else {
                    format!(
                        "🛡 <b>ПРОВАЛ НАБЕГА!</b>\n\n\
                         Клан <b>{}</b> дал жесткий отпор вашему нападению.\n\
                         В панике ваши бойцы потеряли часть своей казны: <b>{lost}</b> сыроежек. 📉",
                        escape_html(&target_clan)
                    )
                };
                let _ = bot.send_html(chat_id, txt).await;
            }
        }
        _ => {}
    }
}

pub async fn cb_clan_inv(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    if parts.len() < 3 {
        return;
    }
    let action = parts[1];
    let invite_id = parts[2];

    let Some(invite_info) = state.active_clan_invites.get(invite_id).map(|e| e.value().clone()) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Приглашение больше не действительно."), true)
            .await;
        return;
    };
    if cb.from.id != invite_info.target {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Это приглашение не для вас!"), true)
            .await;
        return;
    }
    state.active_clan_invites.remove(invite_id);
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;

    if action == "no" {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ Приглашение в клан отклонено.",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    let Ok(t_data) = state.user_mgr.get_user_data(chat_id, invite_info.target, None, None).await else { return };
    if t_data.get("clan").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty()) {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ Пользователь уже состоит в другом клане.",
            ))
            .await;
        return;
    }
    let Ok(Some(mut c_data)) = state.db.get_doc(&clan_doc_path(chat_id, &invite_info.clan_name)).await else {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ Этот клан больше не существует.",
            ))
            .await;
        return;
    };
    let mut members = i64_vec(c_data.get("members"));
    if !members.contains(&invite_info.target) {
        members.push(invite_info.target);
    }
    c_data["members"] = json!(members);
    let _ = state
        .db
        .set_doc(&clan_doc_path(chat_id, &invite_info.clan_name), c_data, true)
        .await;
    let _ = state
        .user_mgr
        .update_user_field(chat_id, invite_info.target, "clan", json!(invite_info.clan_name))
        .await;
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(
            chat_id,
            msg.message_id,
            format!(
                "✅ <b>{}</b> успешно вступил(а) в клан <b>{}</b>!",
                escape_html(&cb.from.full_name()),
                escape_html(&invite_info.clan_name),
            ),
        ))
        .await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}
