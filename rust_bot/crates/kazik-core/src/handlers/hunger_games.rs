use std::sync::Arc;
use std::time::Duration;

use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, Message,
    SendMessageParams,
};
use rand::seq::SliceRandom;
use rand::Rng;
use serde_json::{json, Value};
use tracing::error;

use crate::escape::escape_html;
use crate::state::{AppState, HgGame, HgPlayer};

async fn is_frontman(state: &AppState, chat_id: i64, user_id: i64) -> bool {
    match state.user_mgr.get_user_data(chat_id, user_id, None, None).await {
        Ok(d) => d.get("is_frontman").and_then(|v| v.as_bool()).unwrap_or(false),
        Err(_) => false,
    }
}

fn is_creator(state: &AppState, user_id: i64) -> bool {
    user_id == state.config.creator_id || state.config.creator_ids.contains(&user_id)
}

async fn safe_process_refunds(
    state: &AppState,
    chat_id: i64,
    players: Vec<HgPlayer>,
    base_bet: i64,
) {
    for p in players {
        let amt = if p.bet_paid > 0 { p.bet_paid } else { base_bet };
        if amt > 0 {
            let _ = state.user_mgr.update_user_balance(chat_id, p.id, amt, None).await;
        }
    }
}

pub async fn cmd_assign_frontman(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        let _ = bot
            .send_html(message.chat.id, "❌ Только Создатель может назначать Фронтменов.")
            .await;
        return;
    }
    let chat_id = message.chat.id;
    let (target_id, target_name) = if let Some(rep) = &message.reply_to_message {
        let Some(tu) = &rep.from else { return };
        (tu.id, escape_html(&tu.full_name()))
    } else if let Some(arg) = raw_args.split_whitespace().next() {
        if let Ok(uid) = arg.parse::<i64>() {
            let d = state.user_mgr.get_user_data(chat_id, uid, None, None).await.ok();
            let name = d
                .as_ref()
                .and_then(|v| v.get("full_name"))
                .and_then(|v| v.as_str())
                .map(escape_html)
                .unwrap_or_else(|| format!("ID: {uid}"));
            (uid, name)
        } else if let Some(uid) = state.user_mgr.find_user_by_username(chat_id, arg).await {
            let d = state.user_mgr.get_user_data(chat_id, uid, None, None).await.ok();
            let name = d
                .as_ref()
                .and_then(|v| v.get("full_name"))
                .and_then(|v| v.as_str())
                .map(escape_html)
                .unwrap_or_else(|| format!("ID: {uid}"));
            (uid, name)
        } else {
            let _ = bot
                .send_html(chat_id, "❌ Пользователь не найден в этом чате.")
                .await;
            return;
        }
    } else {
        let _ = bot
            .send_html(chat_id, "Использование: <code>/фронтмен [реплай | ID | @username]</code>")
            .await;
        return;
    };

    let _ = state
        .user_mgr
        .update_user_field(chat_id, target_id, "is_frontman", json!(true))
        .await;
    let _ = bot
        .send_html(
            chat_id,
            format!("🎭 <b>{target_name}</b> теперь официально <b>Фронтмен</b> голодных игр!"),
        )
        .await;
}

pub async fn cmd_remove_frontman(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        let _ = bot
            .send_html(message.chat.id, "❌ Только Создатель может снимать Фронтменов.")
            .await;
        return;
    }
    let chat_id = message.chat.id;
    let (target_id, target_name) = if let Some(rep) = &message.reply_to_message {
        let Some(tu) = &rep.from else { return };
        (tu.id, escape_html(&tu.full_name()))
    } else if let Some(arg) = raw_args.split_whitespace().next() {
        if let Ok(uid) = arg.parse::<i64>() {
            let d = state.user_mgr.get_user_data(chat_id, uid, None, None).await.ok();
            let name = d
                .as_ref()
                .and_then(|v| v.get("full_name"))
                .and_then(|v| v.as_str())
                .map(escape_html)
                .unwrap_or_else(|| format!("ID: {uid}"));
            (uid, name)
        } else if let Some(uid) = state.user_mgr.find_user_by_username(chat_id, arg).await {
            let d = state.user_mgr.get_user_data(chat_id, uid, None, None).await.ok();
            let name = d
                .as_ref()
                .and_then(|v| v.get("full_name"))
                .and_then(|v| v.as_str())
                .map(escape_html)
                .unwrap_or_else(|| format!("ID: {uid}"));
            (uid, name)
        } else {
            let _ = bot
                .send_html(chat_id, "❌ Пользователь не найден в этом чате.")
                .await;
            return;
        }
    } else {
        let _ = bot
            .send_html(
                chat_id,
                "Использование: <code>/убрать_фронтмена [реплай | ID | @username]</code>",
            )
            .await;
        return;
    };

    let _ = state
        .user_mgr
        .update_user_field(chat_id, target_id, "is_frontman", json!(false))
        .await;
    let _ = bot
        .send_html(
            chat_id,
            format!("🎭 С <b>{target_name}</b> снята маска <b>Фронтмена</b>."),
        )
        .await;
}

pub async fn cmd_hg_create(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;

    if !is_frontman(state, chat_id, user_id).await {
        let _ = bot
            .send_html(chat_id, "❌ У вас нет маски Фронтмена для проведения этих игр.")
            .await;
        return;
    }
    let bet = if let Some(arg) = raw_args.split_whitespace().next() {
        match arg.parse::<i64>() {
            Ok(v) => v.clamp(100, 50_000_000),
            Err(_) => {
                let _ = bot.send_html(chat_id, "Ставка должна быть числом.").await;
                return;
            }
        }
    } else {
        1000
    };

    let lock = state
        .hg_locks
        .entry(chat_id)
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone();
    let _guard = lock.lock().await;
    if state.active_hg_games.contains_key(&chat_id) {
        drop(_guard);
        let _ = bot
            .send_html(chat_id, "❌ В этом чате уже идет подготовка или проведение игр.")
            .await;
        return;
    }

    state.active_hg_games.insert(
        chat_id,
        HgGame {
            state: "lobby".to_string(),
            players: Vec::new(),
            bet,
            host_id: user_id,
            host_name: user.full_name(),
            expires: now_secs() + 300.0,
        },
    );
    drop(_guard);

    let kb = InlineKeyboardBuilder::new()
        .button("Вступить в игру 🗡", format!("hg_join_{chat_id}"))
        .button("НАЧАТЬ ЖАТВУ 🩸", format!("hg_start_{chat_id}"))
        .adjust(1)
        .as_markup();
    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "🏆 <b>ГОЛОДНЫЕ ИГРЫ НАЧИНАЮТСЯ!</b>\n\n\
                     🎭 Организатор: <b>{}</b>\n\
                     💰 Взнос: <b>{bet}</b> сыр.\n\
                     👥 Игроков: <b>0 / 10</b> (Минимум 3)\n\n\
                     Жмите кнопку ниже, чтобы рискнуть жизнью ради сыра!",
                    escape_html(&user.full_name())
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cmd_hg_cancel(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let Some(entry) = state.active_hg_games.get(&chat_id) else {
        let _ = bot
            .send_html(chat_id, "❌ В этом чате нет активных Голодных Игр.")
            .await;
        return;
    };
    let host_id = entry.host_id;
    let game_state = entry.state.clone();
    drop(entry);

    if !is_creator(state, user_id) && user_id != host_id {
        let _ = bot
            .send_html(
                chat_id,
                "❌ Только организатор этих игр или Создатель могут их отменить.",
            )
            .await;
        return;
    }
    if game_state != "lobby" && !is_creator(state, user_id) {
        let _ = bot
            .send_html(chat_id, "❌ Игры уже начались, отменить нельзя!")
            .await;
        return;
    }
    if let Some((_, removed)) = state.active_hg_games.remove(&chat_id) {
        safe_process_refunds(state, chat_id, removed.players, removed.bet).await;
    }
    let _ = bot
        .send_html(
            chat_id,
            "🛑 <b>ГОЛОДНЫЕ ИГРЫ ОТМЕНЕНЫ!</b> Все взносы будут возвращены участникам.",
        )
        .await;
}

pub async fn cmd_hg_reset(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if !is_creator(state, user.id) && !is_frontman(state, chat_id, user.id).await {
        return;
    }
    let kb = InlineKeyboardBuilder::new()
        .button("Да, сбросить 🧨", "hg_reset_confirm")
        .button("Отмена ❌", "hg_reset_cancel")
        .adjust(2)
        .as_markup();
    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                "⚠️ <b>ЭКСТРЕННЫЙ ПЕРЕЗАПУСК</b> ⚠️\n\n\
                 Вы уверены, что хотите прервать игры?\n\
                 • <i>Для Фронтмена: сбросятся все ВАШИ игры во всех чатах.</i>\n\
                 • <i>Для Создателя: сбросятся ВООБЩЕ ВСЕ игры в памяти бота.</i>",
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn handle_hg_callback(state: &Arc<AppState>, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let Some(msg) = &cb.message else { return };
    let user_id = cb.from.id;

    if data_str == "hg_reset_cancel" {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                msg.chat.id,
                msg.message_id,
                "✅ Действие отменено.",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if data_str == "hg_reset_confirm" {
        let admin = is_creator(state, user_id);
        let text = if admin {
            let keys: Vec<i64> = state.active_hg_games.iter().map(|e| *e.key()).collect();
            let count = keys.len();
            for cid in keys {
                if let Some((_, g)) = state.active_hg_games.remove(&cid) {
                    safe_process_refunds(state, cid, g.players, g.bet).await;
                }
            }
            format!("🚨 <b>ГЛОБАЛЬНЫЙ СБРОС:</b> Очищено чатов: <b>{count}</b>. Запущен процесс возврата средств.")
        } else {
            let keys: Vec<i64> = state
                .active_hg_games
                .iter()
                .filter(|e| e.value().host_id == user_id)
                .map(|e| *e.key())
                .collect();
            if keys.is_empty() {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("У тебя нет активных игр для сброса."), true)
                    .await;
                return;
            }
            let count = keys.len();
            for cid in keys {
                if let Some((_, g)) = state.active_hg_games.remove(&cid) {
                    safe_process_refunds(state, cid, g.players, g.bet).await;
                }
            }
            format!("🧹 <b>Твои игры сброшены!</b> Очищено чатов: <b>{count}</b>. Средства возвращаются участникам.\nТеперь ты можешь создавать новые.")
        };
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(msg.chat.id, msg.message_id, text))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if let Some(cid_str) = data_str.strip_prefix("hg_join_") {
        let Ok(chat_id) = cid_str.parse::<i64>() else { return };
        let lock = state
            .hg_locks
            .entry(chat_id)
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone();
        let _guard = lock.lock().await;

        let base_bet = {
            let Some(g) = state.active_hg_games.get(&chat_id) else {
                let _ = bot
                    .answer_callback_query(
                        &cb.id,
                        Some("Игры уже закончились или не начинались."),
                        true,
                    )
                    .await;
                return;
            };
            if g.state != "lobby" {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("Игра уже в процессе!"), true)
                    .await;
                return;
            }
            if g.players.iter().any(|p| p.id == user_id) {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("Вы уже в списке трибутов."), true)
                    .await;
                return;
            }
            if g.players.len() >= 10 {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("Арена переполнена! Максимум 10 человек."), true)
                    .await;
                return;
            }
            g.bet
        };

        let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
        let u_lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let u_guard = u_lock.lock().await;
        let Ok(mut ud) = state
            .user_mgr
            .get_user_data_locked(eff_cid, user_id, Some(&cb.from.full_name()), cb.from.username.as_deref())
            .await
        else {
            return;
        };
        let is_banned = ud.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false);
        if is_banned {
            drop(u_guard);
            drop(_guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("🚫 Вы заблокированы."), true)
                .await;
            return;
        }
        let is_vip = ud.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false);
        let bet = if is_vip {
            ((base_bet as f64) * 0.8) as i64
        } else {
            base_bet
        };
        let bal = ud.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        if bal < bet {
            drop(u_guard);
            drop(_guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("Недостаточно сыроежек для взноса!"), true)
                .await;
            return;
        }
        let mut inv = ud
            .get("inventory")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let condom_cnt = inv.get("condom").and_then(|v| v.as_i64()).unwrap_or(0);
        let has_condom = condom_cnt > 0;
        if has_condom {
            if condom_cnt <= 1 {
                inv.remove("condom");
            } else {
                inv.insert("condom".to_string(), json!(condom_cnt - 1));
            }
        }
        let now = now_secs();
        let active_diseases: Vec<String> = ud
            .get("diseases")
            .and_then(|v| v.as_object())
            .map(|m| {
                m.iter()
                    .filter(|(_, exp)| exp.as_f64().unwrap_or(0.0) > now)
                    .map(|(k, _)| k.clone())
                    .collect()
            })
            .unwrap_or_default();

        let pname = ud
            .get("full_name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| cb.from.full_name());

        ud["balance"] = json!(bal - bet);
        ud["inventory"] = Value::Object(inv);
        state.user_mgr.set_in_cache(eff_cid, user_id, ud).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        drop(u_guard);
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

        let pdata = HgPlayer {
            id: user_id,
            name: pname,
            health: 100,
            is_vip,
            has_condom,
            diseases: active_diseases,
            bet_paid: bet,
        };
        let (host_name, bet_disp, names_list) = {
            let Some(mut g) = state.active_hg_games.get_mut(&chat_id) else {
                return;
            };
            g.players.push(pdata);
            let list: Vec<String> = g
                .players
                .iter()
                .map(|p| format!("— {}", escape_html(&p.name)))
                .collect();
            (g.host_name.clone(), g.bet, list)
        };

        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("Вы вступили в Голодные Игры! Да пребудет с вами удача."),
                false,
            )
            .await;

        let kb = InlineKeyboardBuilder::new()
            .button("Вступить в игру 🗡", format!("hg_join_{chat_id}"))
            .button("НАЧАТЬ ЖАТВУ 🩸", format!("hg_start_{chat_id}"))
            .adjust(1)
            .as_markup();
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(
                    msg.chat.id,
                    msg.message_id,
                    format!(
                        "🏆 <b>ГОЛОДНЫЕ ИГРЫ: СБОР ТРИБУТОВ</b>\n\n\
                         🎭 Организатор: <b>{}</b>\n\
                         💰 Взнос: <b>{bet_disp}</b> сыр.\n\
                         👥 Игроков: <b>{} / 10</b>\n\n\
                         <b>Список участников:</b>\n{}",
                        escape_html(&host_name),
                        names_list.len(),
                        names_list.join("\n")
                    ),
                )
                .markup(Some(kb)),
            )
            .await;
        return;
    }

    if let Some(cid_str) = data_str.strip_prefix("hg_start_") {
        let Ok(chat_id) = cid_str.parse::<i64>() else { return };
        let lock = state
            .hg_locks
            .entry(chat_id)
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone();
        let _guard = lock.lock().await;
        {
            let Some(mut g) = state.active_hg_games.get_mut(&chat_id) else {
                drop(_guard);
                let _ = bot
                    .answer_callback_query(&cb.id, Some("Игра уже закончилась или не найдена."), true)
                    .await;
                return;
            };
            if g.state != "lobby" {
                drop(g);
                drop(_guard);
                let _ = bot
                    .answer_callback_query(&cb.id, Some("Игра уже запущена!"), true)
                    .await;
                return;
            }
            if user_id != g.host_id {
                drop(g);
                drop(_guard);
                let _ = bot
                    .answer_callback_query(&cb.id, Some("Только Фронтмен может дать сигнал к началу!"), true)
                    .await;
                return;
            }
            if g.players.len() < 3 {
                drop(g);
                drop(_guard);
                let _ = bot
                    .answer_callback_query(
                        &cb.id,
                        Some("Нужно минимум 3 трибута для начала резни!"),
                        true,
                    )
                    .await;
                return;
            }
            g.state = "running".to_string();
        }
        drop(_guard);
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                msg.chat.id,
                msg.message_id,
                "🔔 <b>ГОНГ ПРОЗВУЧАЛ! ТРИБУТЫ БЕГУТ К РОГУ ИЗОБИЛИЯ!</b>",
            ))
            .await;
        let st = Arc::clone(state);
        let b = Arc::clone(&state.bot);
        tokio::spawn(async move {
            run_hg_simulation(st, b, chat_id).await;
        });
    }
}

struct HgEvent {
    text: &'static str,
    hp: i64,
    target_p1: bool,
}

const HG_EVENTS: &[HgEvent] = &[
    HgEvent { text: "🍎 {p1} нашел спонсорскую посылку с едой (+25 HP).", hp: 25, target_p1: true },
    HgEvent { text: "🗡 {p1} ранил {p2} в честной дуэли (-35 HP).", hp: -35, target_p1: false },
    HgEvent { text: "🏹 {p1} подстрелил {p2} из засады (-30 HP).", hp: -30, target_p1: false },
    HgEvent { text: "🪵 {p1} наступил на шипы в лесу (-20 HP).", hp: -20, target_p1: true },
    HgEvent { text: "🧗 {p1} упал с крутого склона (-40 HP).", hp: -40, target_p1: true },
    HgEvent { text: "🐍 {p1} укусила гадюка (-15 HP).", hp: -15, target_p1: true },
    HgEvent { text: "🍓 {p1} нашел лечебные ягоды (+15 HP).", hp: 15, target_p1: true },
    HgEvent { text: "🔥 {p1} случайно обжегся, разводя костер (-10 HP).", hp: -10, target_p1: true },
    HgEvent { text: "💧 {p1} утолил жажду из чистого ручья (+10 HP).", hp: 10, target_p1: true },
    HgEvent { text: "🐝 На {p1} напал рой диких ос (-25 HP).", hp: -25, target_p1: true },
    HgEvent { text: "⚡️ В {p1} чуть не попала молния! (-30 HP).", hp: -30, target_p1: true },
    HgEvent { text: "🍄 {p1} съел подозрительный гриб... (-20 HP).", hp: -20, target_p1: true },
    HgEvent { text: "🎁 Спонсоры прислали {p1} бинты (+40 HP).", hp: 40, target_p1: true },
    HgEvent { text: "🔪 {p1} и {p2} сцепились в рукопашную! {p1} ранил {p2} (-25 HP).", hp: -25, target_p1: false },
    HgEvent { text: "🐺 Дикие звери напали на {p1}! (-45 HP).", hp: -45, target_p1: true },
];

async fn run_hg_simulation(state: Arc<AppState>, bot: Arc<BotClient>, chat_id: i64) {
    let Some((mut players, host_id, host_name)) = state.active_hg_games.get(&chat_id).map(|g| {
        (g.players.clone(), g.host_id, g.host_name.clone())
    }) else {
        return;
    };

    for p in &mut players {
        p.health = 100;
    }
    let total_pool: i64 = players.iter().fold(0_i64, |acc, p| acc.saturating_add(p.bet_paid));
    let mut main_msg_id = bot
        .send_html(chat_id, "🚀 <b>Игры начались! Высадка на арену...</b>")
        .await
        .ok()
        .map(|m| m.message_id);

    let fast = std::env::var("KAZIK_FAST_ANIM").as_deref() == Ok("1");
    let delay = if fast {
        Duration::from_millis(20)
    } else {
        Duration::from_secs(5)
    };

    let mut round_num = 1_usize;
    let mut all_logs: Vec<String> = Vec::new();

    while players.len() > 1 {
        tokio::time::sleep(delay).await;
        let round_logs = {
            let mut rng = rand::thread_rng();
            let mut logs = vec![format!("📅 <b>ДЕНЬ {round_num}</b>")];

            if rng.gen::<f64>() < 0.15 {
                let idx = rng.gen_range(0..players.len());
                if !players[idx].is_vip && !players[idx].has_condom && !players[idx].diseases.iter().any(|d| d == "hiv") {
                    players[idx].diseases.push("hiv".to_string());
                    logs.push(format!(
                        "🤮 <b>{}</b> наступил на зараженную иглу! Кажется, это ВИЧ...",
                        escape_html(&players[idx].name)
                    ));
                }
            }

            let num_events = if players.len() > 4 { rng.gen_range(2..=3) } else { 2 };
            for _ in 0..num_events {
                if players.len() <= 1 {
                    break;
                }
                let evt = HG_EVENTS.choose(&mut rng).unwrap();
                let i1 = rng.gen_range(0..players.len());
                let i2 = if players.len() > 1 {
                    let candidates: Vec<usize> = (0..players.len()).filter(|&x| x != i1).collect();
                    *candidates.choose(&mut rng).unwrap()
                } else {
                    i1
                };
                let p1_name = escape_html(&players[i1].name);
                let p2_name = escape_html(&players[i2].name);
                let target_idx = if evt.target_p1 { i1 } else { i2 };

                let mut hp_change = evt.hp;
                if hp_change < 0 && players[target_idx].is_vip && rng.gen::<f64>() < 0.3 {
                    logs.push(format!(
                        "🛡 <b>{}</b> чудом избежал серьезной раны!",
                        escape_html(&players[target_idx].name)
                    ));
                    continue;
                }
                if players[target_idx].diseases.iter().any(|d| d == "hiv") && hp_change < 0 {
                    hp_change = ((hp_change as f64) * 1.5) as i64;
                }
                players[target_idx].health = (players[target_idx].health + hp_change).min(100);
                let mut entry_txt = evt.text.replace("{p1}", &p1_name).replace("{p2}", &p2_name);
                if players[target_idx].health <= 0 {
                    players[target_idx].health = 0;
                    entry_txt.push_str(&format!(
                        "\n💀 <b>{} ПОГИБ!</b>",
                        escape_html(&players[target_idx].name)
                    ));
                    players.remove(target_idx);
                }
                logs.push(entry_txt);
            }
            logs
        };

        let status_lines: Vec<String> = players
            .iter()
            .map(|p| format!("— {} ({} HP)", escape_html(&p.name), p.health))
            .collect();
        all_logs.push(round_logs.join("\n"));
        if all_logs.len() > 2 {
            all_logs.remove(0);
        }
        let full_text = format!(
            "🏆 <b>ГОЛОДНЫЕ ИГРЫ В РАЗГАРЕ</b>\n\n{}\n\n📊 <b>Живые:</b>\n{}",
            all_logs.join("\n\n"),
            status_lines.join("\n")
        );
        if let Some(mid) = main_msg_id {
            if bot
                .edit_message_text(EditMessageTextParams::new(chat_id, mid, &full_text))
                .await
                .is_err()
            {
                main_msg_id = bot.send_html(chat_id, &full_text).await.ok().map(|m| m.message_id);
            }
        } else {
            main_msg_id = bot.send_html(chat_id, &full_text).await.ok().map(|m| m.message_id);
        }
        round_num += 1;
    }

    if let Some(winner) = players.first() {
        let frontman_fee = ((total_pool as f64) * 0.05) as i64;
        let prize = total_pool - frontman_fee;

        if let Err(e) = state
            .user_mgr
            .update_user_balance(chat_id, winner.id, prize, None)
            .await
        {
            error!("HG prize update error: {e}");
        }
        if winner.diseases.iter().any(|d| d == "hiv") {
            let eff_cid = state.user_mgr.resolve_chat_id(chat_id, winner.id);
            let u_lock = state.user_mgr.get_user_lock(eff_cid, winner.id);
            let _g = u_lock.lock().await;
            if let Ok(mut wd) = state.user_mgr.get_user_data_locked(eff_cid, winner.id, None, None).await {
                let mut d_map = wd.get("diseases").and_then(|v| v.as_object()).cloned().unwrap_or_default();
                if !d_map.contains_key("hiv") {
                    d_map.insert("hiv".into(), json!(now_secs() + 3600.0));
                    wd["diseases"] = Value::Object(d_map);
                    state.user_mgr.set_in_cache(eff_cid, winner.id, wd).await;
                    state.user_mgr.mark_dirty(eff_cid, winner.id);
                }
            }
        }
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, host_id, frontman_fee, None)
            .await;

        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "👑 <b>ПОБЕДИТЕЛЬ ГОЛОДНЫХ ИГР — {}!</b>\n\n\
                     💰 Выигрыш: <b>{prize}</b> сыр.\n\
                     🎭 Фронтмен {} получил <b>{frontman_fee}</b> за организацию.",
                    escape_html(&winner.name),
                    escape_html(&host_name)
                ),
            )
            .await;
    }
    state.active_hg_games.remove(&chat_id);
}
