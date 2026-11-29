use kazik_db::user_manager::{now_secs, record_unsettled_transfer};
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, Message,
    SendMessageParams,
};
use serde_json::{json, Value};

use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::state::{AppState, DealKind, DealOffer};

fn gen_deal_id(prefix: &str) -> String {
    let raw = format!("{prefix}_{}", (now_secs() * 1000.0) as u64);
    raw.chars()
        .rev()
        .take(10)
        .collect::<String>()
        .chars()
        .rev()
        .collect()
}

pub async fn cmd_contract(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;

    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Сделай реплай на того, с кем заключаешь договор.")
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };

    let sick = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user.id, None).await;
    if sick.iter().any(|d| d == "donovanosis") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Донованоз</b>: Строгий запрет на заключение договоров. Партнер боится подписывать с вами бумаги.",
            )
            .await;
        return;
    }

    let text = raw_args.trim();
    if text.is_empty() {
        let _ = bot.send_html(chat_id, "Напиши суть договора: договор [текст]").await;
        return;
    }

    let deal_id = gen_deal_id("con");
    state.active_deals.insert(
        deal_id.clone(),
        DealOffer {
            kind: DealKind::Contract {
                text: text.to_string(),
            },
            from_id: user.id,
            to_id: target.id,
        },
    );

    let kb = InlineKeyboardBuilder::new()
        .button("Подписать ✍️", format!("deal_yes_{deal_id}"))
        .button("Отказаться ❌", format!("deal_no_{deal_id}"))
        .adjust(2)
        .as_markup();

    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "📜 <b>ОФИЦИАЛЬНЫЙ ДОГОРОВ</b>\n\n\
                     Между <b>{}</b> и <b>{}</b>\n\n\
                     <b>Суть:</b> {}\n\n\
                     Второй стороне нужно подписать документ.",
                    escape_html(&user.full_name()),
                    escape_html(&target.full_name()),
                    escape_html(text),
                )
                .replace("ДОГОРОВ", "ДОГОВОР"),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cmd_deal(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Сделай реплай на партнера по сделке.")
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };
    if user.id == target.id {
        let _ = bot.send_html(chat_id, "❌ Нельзя заключать сделку с самим собой.").await;
        return;
    }

    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if args.len() < 2 {
        let _ = bot
            .send_html(chat_id, "Использование: сделка [цена] [предмет] [доп. условия]")
            .await;
        return;
    }

    let Ok(price) = args[0].parse::<i64>() else {
        return;
    };
    if price <= 0 {
        let _ = bot.send_html(chat_id, "Цена должна быть больше нуля.").await;
        return;
    }
    let item_name = args[1].to_lowercase();
    let condition = if args.len() > 2 {
        args[2..].join(" ")
    } else {
        "Нет".into()
    };

    let Ok(seller_data) = state.user_mgr.get_user_data(chat_id, user.id, None, None).await else {
        return;
    };
    let has_item = seller_data
        .get("inventory")
        .and_then(|v| v.get(&item_name))
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        > 0;
    if !has_item {
        let _ = bot
            .send_html(
                chat_id,
                format!("У тебя нет предмета '{}' в инвентаре.", escape_html(&item_name)),
            )
            .await;
        return;
    }

    let deal_id = gen_deal_id("sell");
    state.active_deals.insert(
        deal_id.clone(),
        DealOffer {
            kind: DealKind::Trade {
                price,
                item: item_name.clone(),
                condition: condition.clone(),
            },
            from_id: user.id,
            to_id: target.id,
        },
    );

    let kb = InlineKeyboardBuilder::new()
        .button("Принять сделку ✅", format!("deal_yes_{deal_id}"))
        .button("Отмена ❌", format!("deal_no_{deal_id}"))
        .adjust(2)
        .as_markup();

    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "🤝 <b>КУПЛЯ-ПРОДАЖА</b>\n\n\
                     Продавец: <b>{}</b>\n\
                     Покупатель: <b>{}</b>\n\n\
                     📦 Предмет: <b>{}</b>\n\
                     💰 Цена: <b>{price}</b> сыр.\n\
                     📝 Доп. условия: {}\n\n\
                     Покупатель, ты согласен?",
                    escape_html(&user.full_name()),
                    escape_html(&target.full_name()),
                    escape_html(&item_name),
                    escape_html(&condition),
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cmd_will(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Сделай реплай на того, кому передаешь всё имущество.")
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };
    if user.id == target.id {
        let _ = bot.send_html(chat_id, "❌ Нельзя передать наследство самому себе.").await;
        return;
    }

    let Ok(sender_data) = state.user_mgr.get_user_data(chat_id, user.id, None, None).await else {
        return;
    };
    if sender_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) < 0
        || sender_data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0) < 0
    {
        let _ = bot
            .send_html(
                chat_id,
                "❌ Нельзя передать наследство с долгами! Сначала закройте свои кредиты.",
            )
            .await;
        return;
    }

    let deal_id = gen_deal_id("will");
    state.active_deals.insert(
        deal_id.clone(),
        DealOffer {
            kind: DealKind::Inheritance,
            from_id: user.id,
            to_id: target.id,
        },
    );

    let kb = InlineKeyboardBuilder::new()
        .button("Принять всё 🏰", format!("deal_yes_{deal_id}"))
        .button("Отказаться 🚫", format!("deal_no_{deal_id}"))
        .adjust(2)
        .as_markup();

    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "⚰️ <b>ПЕРЕДАЧА НАСЛЕДСТВА</b>\n\n\
                     <b>{}</b> хочет передать ВСЁ своё имущество (деньги, банк, инвентарь) пользователю <b>{}</b>.\n\n\
                     Это действие нельзя отменить. Ты принимаешь дар?",
                    escape_html(&user.full_name()),
                    escape_html(&target.full_name()),
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cb_deal(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.splitn(3, '_').collect();
    if parts.len() < 3 {
        return;
    }
    let action = parts[1];
    let deal_id = parts[2];

    let Some(info) = state.active_deals.get(deal_id).map(|e| e.value().clone()) else {
        let _ = bot.answer_callback_query(&cb.id, Some("Сделка просрочена."), true).await;
        return;
    };
    if cb.from.id != info.to_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⚠️ Эта кнопка не для тебя!"), true)
            .await;
        return;
    }
    state.active_deals.remove(deal_id);
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;

    if action == "no" {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ Сделка отклонена второй стороной.",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    match info.kind {
        DealKind::Contract { text } => {
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    format!(
                        "✅ <b>Договор подписан обеими сторонами!</b>\n\nСуть: {}",
                        escape_html(&text)
                    ),
                ))
                .await;
        }
        DealKind::Trade { price, item, .. } => {
            let buyer_id = info.to_id;
            let seller_id = info.from_id;
            let (id1, id2) = state.user_mgr.ordered_user_pair(chat_id, buyer_id, seller_id);
            let lock1 = state.user_mgr.get_user_lock(chat_id, id1);
            let lock2 = state.user_mgr.get_user_lock(chat_id, id2);
            let _g1 = lock1.lock().await;
            let _g2 = lock2.lock().await;

            let Ok(mut buyer_data) = state.user_mgr.get_user_data_locked(chat_id, buyer_id, None, None).await else {
                return;
            };
            let Ok(mut seller_data) = state.user_mgr.get_user_data_locked(chat_id, seller_id, None, None).await else {
                return;
            };

            if buyer_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false)
                || seller_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false)
            {
                drop(_g2);
                drop(_g1);
                let _ = bot
                    .edit_message_text(EditMessageTextParams::new(
                        chat_id,
                        msg.message_id,
                        "❌ Сделка отклонена: один из участников заблокирован.",
                    ))
                    .await;
                let _ = bot.answer_callback_query(&cb.id, None, false).await;
                return;
            }

            let b_bal = buyer_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
            if b_bal < price {
                drop(_g2);
                drop(_g1);
                let _ = bot
                    .edit_message_text(EditMessageTextParams::new(
                        chat_id,
                        msg.message_id,
                        "❌ У покупателя не хватило денег!",
                    ))
                    .await;
                let _ = bot.answer_callback_query(&cb.id, None, false).await;
                return;
            }

            let mut s_inv = seller_data
                .get("inventory")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            let s_qty = s_inv.get(&item).and_then(|v| v.as_i64()).unwrap_or(0);
            if s_qty <= 0 {
                drop(_g2);
                drop(_g1);
                let _ = bot
                    .edit_message_text(EditMessageTextParams::new(
                        chat_id,
                        msg.message_id,
                        "❌ Произошла ошибка: предмета больше нет у продавца.",
                    ))
                    .await;
                let _ = bot.answer_callback_query(&cb.id, None, false).await;
                return;
            }

            let s_bal = seller_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
            let Some(new_s_bal) = s_bal.checked_add(price) else {
                drop(_g2);
                drop(_g1);
                let _ = bot.answer_callback_query(&cb.id, Some("❌ Переполнение баланса."), true).await;
                return;
            };

            if s_qty == 1 {
                s_inv.remove(&item);
            } else {
                s_inv.insert(item.clone(), json!(s_qty - 1));
            }
            seller_data["inventory"] = Value::Object(s_inv);
            seller_data["balance"] = json!(new_s_bal);

            let mut b_inv = buyer_data
                .get("inventory")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            let b_qty = b_inv.get(&item).and_then(|v| v.as_i64()).unwrap_or(0);
            b_inv.insert(item.clone(), json!(b_qty.saturating_add(1)));
            buyer_data["inventory"] = Value::Object(b_inv);
            buyer_data["balance"] = json!(b_bal - price);

            state.user_mgr.set_in_cache(chat_id, buyer_id, buyer_data).await;
            state.user_mgr.set_in_cache(chat_id, seller_id, seller_data).await;
            state.user_mgr.mark_dirty(chat_id, buyer_id);
            state.user_mgr.mark_dirty(chat_id, seller_id);
            drop(_g2);
            drop(_g1);
            let _ = state.user_mgr.flush_user_cache_immediately(chat_id, buyer_id).await;
            let _ = state.user_mgr.flush_user_cache_immediately(chat_id, seller_id).await;

            let _ = bot
                .edit_message_text(EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    format!(
                        "✅ <b>Сделка завершена!</b>\nПредмет <b>{}</b> перешел к новому владельцу за <b>{price}</b> сыр.",
                        escape_html(&item)
                    ),
                ))
                .await;
        }
        DealKind::Inheritance => {
            let sender_id = info.from_id;
            let target_id = info.to_id;
            let (id1, id2) = state.user_mgr.ordered_user_pair(chat_id, sender_id, target_id);
            let lock1 = state.user_mgr.get_user_lock(chat_id, id1);
            let lock2 = state.user_mgr.get_user_lock(chat_id, id2);
            let _g1 = lock1.lock().await;
            let _g2 = lock2.lock().await;

            let Ok(mut s_data) = state.user_mgr.get_user_data_locked(chat_id, sender_id, None, None).await else {
                return;
            };
            let total_cash = s_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
            let total_bank = s_data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
            if total_cash < 0 || total_bank < 0 {
                let _ = bot
                    .edit_message_text(EditMessageTextParams::new(
                        chat_id,
                        msg.message_id,
                        "❌ Наследство отклонено: у завещателя обнаружены долги по кредитам или балансу.",
                    ))
                    .await;
                let _ = bot.answer_callback_query(&cb.id, None, false).await;
                return;
            }

            let Ok(mut t_data) = state.user_mgr.get_user_data_locked(chat_id, target_id, None, None).await else {
                return;
            };
            if t_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false)
                || s_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false)
            {
                drop(_g2);
                drop(_g1);
                let _ = bot
                    .edit_message_text(EditMessageTextParams::new(
                        chat_id,
                        msg.message_id,
                        "❌ Наследство отклонено: один из участников заблокирован.",
                    ))
                    .await;
                let _ = bot.answer_callback_query(&cb.id, None, false).await;
                return;
            }

            let t_bal = t_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
            let t_bank = t_data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
            t_data["balance"] = json!(t_bal.saturating_add(total_cash));
            t_data["bank_deposit"] = json!(t_bank.saturating_add(total_bank));
            let inherited_sum = total_cash.saturating_add(total_bank);
            if inherited_sum > 0 {
                record_unsettled_transfer(&mut t_data, inherited_sum);
            }

            let mut target_inv = t_data.get("inventory").and_then(|v| v.as_object()).cloned().unwrap_or_default();
            if let Some(s_inv) = s_data.get("inventory").and_then(|v| v.as_object()) {
                for (k, v) in s_inv {
                    let prev = target_inv.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
                    target_inv.insert(k.clone(), json!(prev + v.as_i64().unwrap_or(0)));
                }
            }
            t_data["inventory"] = Value::Object(target_inv);

            let mut target_biz = t_data.get("biz_levels").and_then(|v| v.as_object()).cloned().unwrap_or_default();
            if let Some(s_biz) = s_data.get("biz_levels").and_then(|v| v.as_object()) {
                for (k, v) in s_biz {
                    let prev = target_biz.get(k).and_then(|x| x.as_i64()).unwrap_or(1);
                    target_biz.insert(k.clone(), json!(prev.max(v.as_i64().unwrap_or(1))));
                }
            }
            t_data["biz_levels"] = Value::Object(target_biz);

            let mut target_crypto = t_data.get("crypto_portfolio").and_then(|v| v.as_object()).cloned().unwrap_or_default();
            if let Some(s_c) = s_data.get("crypto_portfolio").and_then(|v| v.as_object()) {
                for (k, v) in s_c {
                    let prev = target_crypto.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
                    target_crypto.insert(k.clone(), json!(prev + v.as_f64().unwrap_or(0.0)));
                }
            }
            t_data["crypto_portfolio"] = Value::Object(target_crypto);

            let mut target_stocks = t_data.get("stocks_portfolio").and_then(|v| v.as_object()).cloned().unwrap_or_default();
            if let Some(s_st) = s_data.get("stocks_portfolio").and_then(|v| v.as_object()) {
                for (k, v) in s_st {
                    let prev = target_stocks.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
                    target_stocks.insert(k.clone(), json!(prev + v.as_i64().unwrap_or(0)));
                }
            }
            t_data["stocks_portfolio"] = Value::Object(target_stocks);

            let mut target_cards = t_data.get("meme_cards").and_then(|v| v.as_object()).cloned().unwrap_or_default();
            if let Some(s_mc) = s_data.get("meme_cards").and_then(|v| v.as_object()) {
                for (k, v) in s_mc {
                    let prev = target_cards.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
                    target_cards.insert(k.clone(), json!(prev + v.as_i64().unwrap_or(0)));
                }
            }
            t_data["meme_cards"] = Value::Object(target_cards);

            s_data["balance"] = json!(0);
            s_data["bank_deposit"] = json!(0);
            s_data["inventory"] = json!({});
            s_data["biz_levels"] = json!({});
            s_data["crypto_portfolio"] = json!({});
            s_data["stocks_portfolio"] = json!({});
            s_data["meme_cards"] = json!({});

            state.user_mgr.set_in_cache(chat_id, target_id, t_data).await;
            state.user_mgr.set_in_cache(chat_id, sender_id, s_data).await;
            state.user_mgr.mark_dirty(chat_id, target_id);
            state.user_mgr.mark_dirty(chat_id, sender_id);
            drop(_g2);
            drop(_g1);
            let _ = state.user_mgr.flush_user_cache_immediately(chat_id, target_id).await;
            let _ = state.user_mgr.flush_user_cache_immediately(chat_id, sender_id).await;

            let _ = bot
                .edit_message_text(EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    "🏰 <b>Наследство принято!</b>\nВсе активы перешли к новому владельцу. Бывший владелец теперь нищий.",
                ))
                .await;
        }
    }
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}
