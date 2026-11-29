use std::sync::Arc;

use kazik_db::user_manager::now_secs;
use kazik_tg::{BotClient, Message};
use rand::seq::SliceRandom;
use rand::Rng;
use serde_json::{json, Map};

use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::state::AppState;
use crate::utils::{format_spaces, format_time_left};

const DICTOR_ANSWERS: &[&str] = &[
    "Бесспорно",
    "Предрешено",
    "Никаких сомнений",
    "Определённо да",
    "Можешь быть уверен в этом",
    "Мне кажется — «да»",
    "Вероятнее всего",
    "Хорошие перспективы",
    "Знаки говорят — «да»",
    "Да",
    "Пока не ясно, попробуй снова",
    "Спроси позже",
    "Лучше не рассказывать",
    "Сейчас нельзя предсказать",
    "Сконцентрируйся и спроси опять",
    "Даже не думай",
    "Мой ответ — «нет»",
    "По моим данным — «нет»",
    "Перспективы не очень хорошие",
    "Весьма сомнительно",
];

pub async fn cmd_dictor(bot: &BotClient, message: &Message) {
    let answer = {
        let mut rng = rand::thread_rng();
        *DICTOR_ANSWERS.choose(&mut rng).unwrap_or(&"Да")
    };
    let _ = bot
        .send_html(message.chat.id, format!("🎱 <b>Диктор говорит:</b> {answer}"))
        .await;
}

pub async fn cmd_steal(state: &Arc<AppState>, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(thief) = &message.from else { return };
    let chat_id = message.chat.id;
    let thief_id = thief.id;
    let thief_name = thief.full_name();

    // Determine target user via reply or @username argument
    let (target_id, target_name_hint, target_username_hint, target_is_bot) =
        if let Some(reply) = &message.reply_to_message {
            let Some(t_user) = &reply.from else {
                let _ = bot
                    .send_html(chat_id, "Не удалось определить цель для кражи.")
                    .await;
                return;
            };
            (
                t_user.id,
                Some(t_user.full_name()),
                t_user.username.clone(),
                t_user.is_bot,
            )
        } else if let Some(arg) = raw_args.split_whitespace().next() {
            if let Some(uid) = state.user_mgr.find_user_by_username(chat_id, arg).await {
                (uid, None, Some(arg.trim_start_matches('@').to_string()), false)
            } else {
                let _ = bot
                    .send_html(
                        chat_id,
                        "🕵️ Ответьте на сообщение игрока или укажите <code>@username</code>, которого хотите обокрасть.",
                    )
                    .await;
                return;
            }
        } else {
            let _ = bot
                .send_html(
                    chat_id,
                    "🕵️ Ответьте на сообщение игрока, которого хотите обокрасть: <code>украсть</code> или <code>/steal</code>",
                )
                .await;
            return;
        };

    if target_is_bot {
        let _ = bot.send_html(chat_id, "🤖 У ботов нет карманов!").await;
        return;
    }
    if target_id == thief_id {
        let _ = bot.send_html(chat_id, "🤡 Нельзя украсть у самого себя!").await;
        return;
    }
    if state.config.creator_ids.contains(&target_id) || target_id == state.config.creator_id {
        let _ = bot
            .send_html(chat_id, "👑 Воровать у Создателя строжайше запрещено!")
            .await;
        return;
    }

    if let Ok(member) = bot.get_chat_member(chat_id, target_id).await {
        if matches!(member.status.as_str(), "creator" | "administrator") {
            let _ = bot
                .send_html(
                    chat_id,
                    "👮‍♂️ Красть у администрации чата слишком опасно! Они сразу отправят вас за решётку.",
                )
                .await;
            return;
        }
    }

    let thief_diseases =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, thief_id, None)
            .await;
    let cooldown_secs = if thief_diseases.iter().any(|d| d == "treponema") {
        7200.0
    } else {
        3600.0
    };

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, thief_id);
    let bank_doc = state
        .db
        .get_doc(&format!("chats/{eff_cid}/banks/{target_id}"))
        .await
        .ok()
        .flatten();

    let (id1, id2) = state.user_mgr.ordered_user_pair(chat_id, thief_id, target_id);
    let lock1 = state.user_mgr.get_user_lock(chat_id, id1);
    let lock2 = state.user_mgr.get_user_lock(chat_id, id2);
    let _g1 = lock1.lock().await;
    let _g2 = lock2.lock().await;

    let Ok(mut thief_data) = state
        .user_mgr
        .get_user_data_locked(chat_id, thief_id, Some(&thief_name), thief.username.as_deref())
        .await
    else {
        return;
    };
    let Ok(mut target_data) = state
        .user_mgr
        .get_user_data_locked(
            chat_id,
            target_id,
            target_name_hint.as_deref(),
            target_username_hint.as_deref(),
        )
        .await
    else {
        return;
    };

    let now = now_secs();
    let last_steal = thief_data
        .get("last_steal_time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if now - last_steal < cooldown_secs {
        let left = (cooldown_secs - (now - last_steal)) as i64;
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "⏳ Вы ещё не отошли от прошлого дела. Подождите <b>{}</b>.",
                    format_time_left(left)
                ),
            )
            .await;
        return;
    }

    let target_inv = target_data
        .get("inventory")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    if target_inv
        .get("sec_bunker")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        > 0
    {
        let _ = bot
            .send_html(
                chat_id,
                "🛡️ У жертвы установлен <b>Личный Бункер</b>! Кража невозможна.",
            )
            .await;
        return;
    }

    let thief_balance = thief_data
        .get("balance")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let target_balance = target_data
        .get("balance")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    if thief_balance < 1000 {
        let _ = bot
            .send_html(
                chat_id,
                "💸 Для выхода на дело нужно минимум <b>1 000</b> сыроежек на случай штрафа.",
            )
            .await;
        return;
    }
    if target_balance <= 0 {
        let _ = bot
            .send_html(chat_id, "🪙 У этой цели пустые карманы — красть нечего.")
            .await;
        return;
    }

    let mut thief_inv: Map<String, serde_json::Value> = thief_data
        .get("inventory")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();

    let stealth_lvl = thief_data
        .get("skills")
        .and_then(|s| s.get("stealth"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let has_fox = thief_data
        .get("pet")
        .and_then(|p| p.get("id"))
        .and_then(|v| v.as_str())
        == Some("fox");
    let has_lockpick = thief_inv
        .get("lockpick")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        > 0;
    let has_mask = thief_inv
        .get("mask")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        > 0;

    let mut chance: i64 = 25 + stealth_lvl * 3;
    if has_fox {
        chance += 15;
    }
    if has_lockpick {
        chance += 15;
        let prev = thief_inv.get("lockpick").and_then(|v| v.as_i64()).unwrap_or(0);
        if prev <= 1 {
            thief_inv.remove("lockpick");
        } else {
            thief_inv.insert("lockpick".into(), json!(prev - 1));
        }
    }
    if thief_diseases.iter().any(|d| d == "syphilis") {
        chance /= 2;
    }
    if target_data
        .get("is_vip")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        chance -= 10;
    }
    if target_data
        .get("is_banker")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        let sec_lvl = bank_doc
            .as_ref()
            .and_then(|d| d.get("upgrade_security"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        chance -= sec_lvl * 4;
    }
    chance = chance.clamp(5, 85);

    let (roll, pct_steal, pct_reverse) = {
        let mut rng = rand::thread_rng();
        (
            rng.gen_range(1..=100),
            rng.gen_range(5..=15),
            rng.gen_range(10..=20),
        )
    };

    let target_display = escape_html(
        target_data
            .get("full_name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Игрок"),
    );
    let safe_thief = escape_html(&thief_name);

    thief_data["last_steal_time"] = json!(now);

    let msg_text = if roll > 95 {
        let fine_raw = (((thief_balance as i128) * (pct_reverse as i128)) / 100).clamp(0, i64::MAX as i128) as i64;
        let max_fine = thief_balance.min(50_000);
        let fine = fine_raw.min(max_fine).max(100.min(max_fine));
        thief_data["balance"] = json!(thief_balance.saturating_sub(fine));
        target_data["balance"] = json!(target_balance.saturating_add(fine));
        format!(
            "🚨 <b>КРИТИЧЕСКИЙ ПРОВАЛ!</b>\n\n\
             {safe_thief} полез в карман к <b>{target_display}</b>, но спалился и сам лишился <b>{}</b> сыроежек в пользу жертвы!",
            format_spaces(fine)
        )
    } else if roll <= chance {
        let raw_amt = (((target_balance as i128) * (pct_steal as i128)) / 100).clamp(0, i64::MAX as i128) as i64;
        let max_steal = target_balance.min(1000);
        let stolen = raw_amt.min(max_steal).max(100.min(max_steal));
        thief_data["balance"] = json!(thief_balance.saturating_add(stolen));
        target_data["balance"] = json!((target_balance.saturating_sub(stolen)).max(0));
        let mut note = format!(
            "🥷 <b>УСПЕШНАЯ КРАЖА!</b>\n\n\
             {safe_thief} незаметно стащил <b>{}</b> сыроежек у игрока <b>{target_display}</b>!",
            format_spaces(stolen)
        );
        if has_lockpick {
            note.push_str("\n🗝️ <i>Отмычка сломалась в процессе.</i>");
        }
        note
    } else {
        let fine_pct = if has_mask { 3 } else { 10 };
        let fine_raw = (((thief_balance as i128) * (fine_pct as i128)) / 100).clamp(0, i64::MAX as i128) as i64;
        let fine = fine_raw.max(1000).min(thief_balance);
        if has_mask {
            let prev = thief_inv.get("mask").and_then(|v| v.as_i64()).unwrap_or(0);
            if prev <= 1 {
                thief_inv.remove("mask");
            } else {
                thief_inv.insert("mask".into(), json!(prev - 1));
            }
        }
        thief_data["balance"] = json!(thief_balance.saturating_sub(fine));
        let mut note = format!(
            "🚔 <b>ПОЛИЦИЯ ПОЙМАЛА ВОРА!</b>\n\n\
             {safe_thief} не смог обокрасть <b>{target_display}</b> и заплатил штраф <b>{}</b> сыроежек.",
            format_spaces(fine)
        );
        if has_mask {
            note.push_str("\n🎭 <i>Маска анонимуса снизила штраф и была сброшена.</i>");
        }
        note
    };

    thief_data["inventory"] = serde_json::Value::Object(thief_inv);

    state.user_mgr.set_in_cache(chat_id, thief_id, thief_data).await;
    state
        .user_mgr
        .set_in_cache(chat_id, target_id, target_data)
        .await;
    state.user_mgr.mark_dirty(chat_id, thief_id);
    state.user_mgr.mark_dirty(chat_id, target_id);
    drop(_g2);
    drop(_g1);
    let _ = state
        .user_mgr
        .flush_user_cache_immediately(chat_id, thief_id)
        .await;
    let _ = state
        .user_mgr
        .flush_user_cache_immediately(chat_id, target_id)
        .await;

    let _ = bot.send_html(chat_id, msg_text).await;
}
