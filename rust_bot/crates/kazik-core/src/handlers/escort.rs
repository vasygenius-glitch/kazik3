use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, Message,
    SendMessageParams,
};
use rand::Rng;
use serde_json::json;

use crate::diseases::{get_active_diseases, infect_full_house, infect_user};
use crate::escape::escape_html;
use crate::state::{AppState, EscortOffer};

fn gen_escort_id() -> String {
    let raw = format!("{}", (now_secs() * 1000.0) as u64);
    raw.chars()
        .rev()
        .take(8)
        .collect::<String>()
        .chars()
        .rev()
        .collect()
}

pub async fn cmd_rent(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Сделай реплай на того, кого хочешь нанять.")
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };
    if user.id == target.id {
        let _ = bot
            .send_html(chat_id, "Самоудовлетворение это бесплатно.")
            .await;
        return;
    }
    if target.is_bot {
        let _ = bot
            .send_html(chat_id, "Бот не оказывает интим-услуги.")
            .await;
        return;
    }
    let Some(amt_str) = raw_args.split_whitespace().next() else {
        let _ = bot.send_html(chat_id, "Укажи цену: нанять [сумма]").await;
        return;
    };
    let Ok(amount) = amt_str.parse::<i64>() else {
        return;
    };
    if amount <= 0 {
        return;
    }

    let Ok(client_data) = state.user_mgr.get_user_data(chat_id, user.id, None, None).await else {
        return;
    };
    if client_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) < amount {
        let _ = bot
            .send_html(chat_id, "У тебя не хватает сыроежек на оплату таких услуг.")
            .await;
        return;
    }

    let deal_id = gen_escort_id();
    state.active_escorts.insert(
        deal_id.clone(),
        EscortOffer {
            amount,
            client_id: user.id,
            hooker_id: target.id,
            deal_type: "rent".into(),
        },
    );
    let kb = InlineKeyboardBuilder::new()
        .button("Согласиться 💋", format!("esc_yes_{deal_id}"))
        .button("Отказаться ❌", format!("esc_no_{deal_id}"))
        .adjust(2)
        .as_markup();

    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "🔞 <b>Заказ интим-услуг!</b>\n\n\
                     <b>{}</b> хочет нанять <b>{}</b> за <b>{amount}</b> сыроежек!\n\n\
                     Согласен(на) на сделку?",
                    escape_html(&user.full_name()),
                    escape_html(&target.full_name()),
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cmd_offer(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Сделай реплай на потенциального клиента.")
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };
    if user.id == target.id || target.is_bot {
        return;
    }
    let Some(amt_str) = raw_args.split_whitespace().next() else {
        let _ = bot.send_html(chat_id, "Укажи цену: эскорт [сумма]").await;
        return;
    };
    let Ok(amount) = amt_str.parse::<i64>() else {
        return;
    };
    if amount <= 0 {
        return;
    }

    let deal_id = gen_escort_id();
    state.active_escorts.insert(
        deal_id.clone(),
        EscortOffer {
            amount,
            client_id: target.id,
            hooker_id: user.id,
            deal_type: "offer".into(),
        },
    );
    let kb = InlineKeyboardBuilder::new()
        .button("Оплатить 💸", format!("esc_yes_{deal_id}"))
        .button("Отказаться ❌", format!("esc_no_{deal_id}"))
        .adjust(2)
        .as_markup();

    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "🔞 <b>Предложение интим-услуг!</b>\n\n\
                     <b>{}</b> предлагает свои услуги <b>{}</b> за <b>{amount}</b> сыроежек!\n\n\
                     Будешь брать?",
                    escape_html(&user.full_name()),
                    escape_html(&target.full_name()),
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cb_escort(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    if parts.len() < 3 {
        return;
    }
    let action = parts[1];
    let deal_id = parts[2];

    let Some(deal_info) = state.active_escorts.get(deal_id).map(|e| e.value().clone()) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Сделка уже неактуальна."), true)
            .await;
        return;
    };

    if deal_info.deal_type == "rent" && cb.from.id != deal_info.hooker_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Решают не за тебя!"), true)
            .await;
        return;
    }
    if deal_info.deal_type == "offer" && cb.from.id != deal_info.client_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Это предложение не для тебя!"), true)
            .await;
        return;
    }

    state.active_escorts.remove(deal_id);
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;

    if action == "no" {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ Сделка сорвалась. Стороны не сошлись в цене.",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    let amount = deal_info.amount;
    let client_id = deal_info.client_id;
    let hooker_id = deal_info.hooker_id;

    let res = state
        .user_mgr
        .update_user_balance(chat_id, client_id, -amount, Some(0))
        .await;
    if !matches!(res, Ok(Some(_))) {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ У клиента не хватило денег на оплату!",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    let tax_percent = state.tax_cache.get_global_tax(&state.db).await;
    let tax_amount = (amount as f64 * (tax_percent as f64 / 100.0)) as i64;
    let net_amount = amount - tax_amount;
    let _ = state.user_mgr.update_user_balance(chat_id, hooker_id, net_amount, None).await;

    let hooker_data = state
        .user_mgr
        .get_user_data(chat_id, hooker_id, None, None)
        .await
        .ok()
        .unwrap_or_default();
    let new_count = hooker_data.get("escort_count").and_then(|v| v.as_i64()).unwrap_or(0) + 1;
    let _ = state
        .user_mgr
        .update_user_field(chat_id, hooker_id, "escort_count", json!(new_count))
        .await;

    let tax_text = if tax_amount > 0 {
        format!(" (Налог сутенеру: {tax_amount})")
    } else {
        String::new()
    };
    let mut result_msg = format!(
        "🔞 <b>ЖЕСТКИЙ ИНТИМ!</b>\n\n\
         Сделка состоялась! Клиент оплатил <b>{amount}</b> сыроежек.\n\
         Путана получила <b>{net_amount}</b> сыроежек{tax_text}."
    );

    let is_creator_client = client_id == state.config.creator_id || state.config.creator_ids.contains(&client_id);
    let is_creator_hooker = hooker_id == state.config.creator_id || state.config.creator_ids.contains(&hooker_id);
    let mut is_creator_involved = false;

    if is_creator_client {
        is_creator_involved = true;
        let _ = infect_full_house(&state.config, &state.user_mgr, chat_id, hooker_id).await;
        result_msg.push_str("\n\n🌟 <b>КЛИЕНТ-БОГ:</b> Мощная энергетика Создателя подавила иммунитет путаны! Она мгновенно получила весь букет ЗППП на 15 минут!");
    } else if is_creator_hooker {
        is_creator_involved = true;
        let _ = infect_full_house(&state.config, &state.user_mgr, chat_id, client_id).await;
        result_msg.push_str("\n\n🌟 <b>ПУТАНА-БОГИНЯ:</b> Невероятная аура Создателя сожгла защиту клиента! Он заразился абсолютно всем на 15 минут!");
    }

    if !is_creator_involved {
        let client_condom = state
            .user_mgr
            .remove_item_from_inventory(chat_id, client_id, "condom", 1)
            .await
            .unwrap_or(false);
        let hooker_condom = state
            .user_mgr
            .remove_item_from_inventory(chat_id, hooker_id, "condom", 1)
            .await
            .unwrap_or(false);
        if client_condom {
            result_msg.push_str("\n\n🎈 Клиент использовал презерватив! 100% защита от ЗППП на один раз.");
        }
        if hooker_condom {
            result_msg.push_str("\n\n🎈 Путана использовала презерватив! 100% защита от ЗППП на один раз.");
        }
        if client_condom || hooker_condom {
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, result_msg))
                .await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        }

        let client_diseases =
            get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, client_id, None).await;
        let hooker_diseases =
            get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, hooker_id, None).await;

        let (infect_c, infect_h) = {
            let mut rng = rand::thread_rng();
            if !client_diseases.is_empty() || !hooker_diseases.is_empty() {
                if rng.gen_range(1..=100) <= 80 {
                    (client_diseases.is_empty(), hooker_diseases.is_empty())
                } else {
                    (false, false)
                }
            } else if rng.gen_range(1..=100) <= 30 {
                match rng.gen_range(0..=2) {
                    0 => (true, false),
                    1 => (false, true),
                    _ => (true, true),
                }
            } else {
                (false, false)
            }
        };

        let mut new_c: Vec<&'static str> = Vec::new();
        let mut new_h: Vec<&'static str> = Vec::new();
        if infect_c {
            new_c = infect_user(&state.config, &state.user_mgr, chat_id, client_id).await;
        }
        if infect_h {
            new_h = infect_user(&state.config, &state.user_mgr, chat_id, hooker_id).await;
        }

        if !new_c.is_empty() || !new_h.is_empty() {
            result_msg.push_str("\n\n⚠️ <b>ОХ НЕПРИЯТНОСТЬ...</b> Кто-то пренебрег защитой!\n");
            if !new_c.is_empty() {
                let c_bal = state
                    .user_mgr
                    .get_user_data(chat_id, client_id, None, None)
                    .await
                    .ok()
                    .and_then(|d| d.get("balance").and_then(|v| v.as_i64()))
                    .unwrap_or(0);
                let penalty = ((c_bal.max(0) as f64) * 0.1) as i64;
                if penalty > 0 {
                    let _ = state.user_mgr.update_user_balance(chat_id, client_id, -penalty, Some(0)).await;
                }
                result_msg.push_str(&format!(
                    "👨‍💼 Клиент подцепил: {}. (Потерял {penalty} сыр. на лечение)\n",
                    new_c.join(", ")
                ));
            }
            if !new_h.is_empty() {
                let h_bal = hooker_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
                let penalty = ((h_bal.max(0) as f64) * 0.1) as i64;
                if penalty > 0 {
                    let _ = state.user_mgr.update_user_balance(chat_id, hooker_id, -penalty, Some(0)).await;
                }
                result_msg.push_str(&format!(
                    "💃 Путана подцепила: {}. (Потеряла {penalty} сыр. на лечение)\n",
                    new_h.join(", ")
                ));
            }
            result_msg.push_str("<i>Проверьте свой статус: /зппп</i>");
        }
    }

    state.cache.delete(&format!("top_escort_list_{chat_id}"));
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, result_msg))
        .await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

fn is_quota_error_msg(err: &str) -> bool {
    err.contains("429") || err.contains("Quota exceeded") || err.contains("RESOURCE_EXHAUSTED")
}

pub async fn cmd_top_escort(state: &AppState, bot: &BotClient, message: &Message) {
    let chat_id = message.chat.id;
    let cache_key = format!("top_escort_list_{chat_id}");
    let top: Vec<(String, i64)> = if let Some(cached) = state.cache.get(&cache_key) {
        cached
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let name = item.get("name")?.as_str()?.to_string();
                        let cnt = item.get("cnt")?.as_i64()?;
                        Some((name, cnt))
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        let col_path = format!("chats/{chat_id}/users");
        let docs = match state.db.query_top_desc(&col_path, "escort_count", 25).await {
            Ok(d) => d,
            Err(e) => {
                let err_str = e.to_string();
                if is_quota_error_msg(&err_str) {
                    let _ = bot
                        .send_html(
                            chat_id,
                            "⏳ База данных временно перегружена (лимит запросов Firestore). Попробуйте позже.",
                        )
                        .await;
                    return;
                }
                match state.db.list_collection(&col_path).await {
                    Ok(d) => d,
                    Err(e2) => {
                        let err2 = e2.to_string();
                        let text = if is_quota_error_msg(&err2) {
                            "⏳ База данных временно перегружена (лимит запросов Firestore). Попробуйте позже.".to_string()
                        } else {
                            format!("❌ Ошибка базы данных: {}", escape_html(&err2))
                        };
                        let _ = bot.send_html(chat_id, text).await;
                        return;
                    }
                }
            }
        };
        let mut parsed: Vec<(String, i64)> = docs
            .into_iter()
            .filter_map(|(_, data)| {
                let cnt = data.get("escort_count").and_then(|v| v.as_i64()).unwrap_or(0);
                let hide = data.get("hide_in_top").and_then(|v| v.as_bool()).unwrap_or(false);
                let banned = data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false);
                if cnt > 0 && !hide && !banned {
                    Some((
                        escape_html(data.get("full_name").and_then(|v| v.as_str()).unwrap_or("Инкогнито")),
                        cnt,
                    ))
                } else {
                    None
                }
            })
            .collect();
        parsed.sort_by(|a, b| b.1.cmp(&a.1));
        parsed.truncate(10);

        let cache_val: Vec<serde_json::Value> = parsed
            .iter()
            .map(|(n, c)| serde_json::json!({ "name": n, "cnt": c }))
            .collect();
        state
            .cache
            .set(cache_key, serde_json::Value::Array(cache_val), Some(300.0));
        parsed
    };

    if top.is_empty() {
        let _ = bot
            .send_html(
                chat_id,
                "🔞 <b>В этом чате пока нет заслуженных тружеников эскорта.</b>\nВсё еще впереди!",
            )
            .await;
        return;
    }
    let mut text = String::from("🔞 <b>ТОП-10 ПУТАН ЧАТА</b> 🔞\n\n");
    for (i, (name, cnt)) in top.into_iter().enumerate() {
        let medal = match i {
            0 => "🥇",
            1 => "🥈",
            2 => "🥉",
            _ => "🔹",
        };
        text.push_str(&format!("{medal} <b>{name}</b> — выебан(а) {cnt} раз(а)\n"));
    }
    let _ = bot.send_html(chat_id, text).await;
}
