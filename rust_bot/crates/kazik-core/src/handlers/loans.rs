use std::sync::Arc;

use kazik_db::user_manager::{now_secs, record_unsettled_transfer};
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, Message,
    SendMessageParams,
};
use serde_json::{json, Map, Value};

use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::handlers::bank::{create_or_update_bank, get_bank_info, invalidate_bank_cache};
use crate::state::{AppState, LoanOffer};
use crate::utils::format_spaces;

pub const DEFAULT_CREDIT_SCORE: i64 = 100;
pub const MIN_CREDIT_SCORE: i64 = 0;
pub const MAX_CREDIT_SCORE: i64 = 500;
pub const SCORE_REWARD_ON_REPAY: i64 = 10;
pub const EARLY_REPAY_DISCOUNT_RATE: f64 = 0.20;
pub const BANKER_COMMISSION_RATE: f64 = 0.10;
pub const EARLY_REPAY_MIN_SECONDS: i64 = 86_400;

pub const MIN_LOAN_AMOUNT: i64 = 1;
pub const MAX_LOAN_AMOUNT: i64 = 10_000_000;
pub const MIN_PERCENT: i64 = 0;
pub const MAX_PERCENT: i64 = 1000;
pub const MIN_TERM_DAYS: i64 = 1;
pub const MAX_TERM_DAYS: i64 = 365;
pub const OFFER_TTL_SECONDS: i64 = 600;
pub const BANK_DEBT_PREFIX: &str = "bank_";

pub fn calc_total_debt(amount: i64, percent: i64) -> i64 {
    ((amount as f64) * (1.0 + (percent as f64) / 100.0)) as i64
}

pub fn calc_interest(amount: i64, percent: i64) -> i64 {
    calc_total_debt(amount, percent) - amount
}

pub fn build_bank_debt_key(
    lender_id: i64,
    due_date: i64,
    guarantor_id: Option<i64>,
    amount: i64,
) -> String {
    let g = guarantor_id
        .map(|id| id.to_string())
        .unwrap_or_else(|| "none".to_string());
    format!("{BANK_DEBT_PREFIX}{lender_id}_{due_date}_{g}_{amount}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedBankDebtKey {
    pub lender_id: i64,
    pub due_date: i64,
    pub guarantor_id: Option<i64>,
    pub principal: i64,
}

pub fn parse_bank_debt_key(key: &str) -> Option<ParsedBankDebtKey> {
    if !key.starts_with(BANK_DEBT_PREFIX) {
        return None;
    }
    let parts: Vec<&str> = key.split('_').collect();
    if parts.len() < 5 {
        return None;
    }
    let lender_id = parts[1].parse::<i64>().ok()?;
    let due_date = parts[2].parse::<i64>().ok()?;
    let guarantor_id = if parts[3] == "none" {
        None
    } else {
        Some(parts[3].parse::<i64>().ok()?)
    };
    let principal = parts[4].parse::<i64>().ok()?;
    Some(ParsedBankDebtKey {
        lender_id,
        due_date,
        guarantor_id,
        principal,
    })
}

pub fn get_credit_score(user_data: &Value) -> i64 {
    let s = user_data
        .get("credit_score")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if s == 0 {
        DEFAULT_CREDIT_SCORE
    } else {
        s
    }
}

pub fn credit_score_label(score: i64) -> &'static str {
    if score >= 400 {
        "🟢 Отличный"
    } else if score >= 250 {
        "🟡 Хороший"
    } else if score >= 100 {
        "🟠 Средний"
    } else if score >= 50 {
        "🔴 Низкий"
    } else {
        "⚫ Критический"
    }
}

pub fn humanize_seconds(seconds: i64) -> String {
    if seconds <= 0 {
        return "просрочено".into();
    }
    let days = seconds / 86400;
    let hours = (seconds % 86400) / 3600;
    let minutes = (seconds % 3600) / 60;
    let mut chunks = Vec::new();
    if days > 0 {
        chunks.push(format!("{days} д."));
    }
    if hours > 0 {
        chunks.push(format!("{hours} ч."));
    }
    if minutes > 0 && days == 0 {
        chunks.push(format!("{minutes} мин."));
    }
    if chunks.is_empty() {
        "меньше минуты".into()
    } else {
        chunks.join(" ")
    }
}

pub fn find_debt_key(debts: &Map<String, Value>, lender_id: i64) -> Option<String> {
    let bank_prefix = format!("{BANK_DEBT_PREFIX}{lender_id}_");
    let mut bank_candidates: Vec<(i64, String)> = Vec::new();
    for (k, v) in debts {
        if k.starts_with(&bank_prefix) && v.as_i64().unwrap_or(0) > 0 {
            let due = parse_bank_debt_key(k).map(|p| p.due_date).unwrap_or(0);
            bank_candidates.push((due, k.clone()));
        }
    }
    if !bank_candidates.is_empty() {
        bank_candidates.sort_by_key(|x| x.0);
        return Some(bank_candidates[0].1.clone());
    }
    let direct_key = lender_id.to_string();
    if debts.get(&direct_key).and_then(|v| v.as_i64()).unwrap_or(0) > 0 {
        return Some(direct_key);
    }
    None
}

fn cleanup_expired_offers(state: &AppState) {
    let current = now_secs() as i64;
    let expired: Vec<String> = state
        .active_loans
        .iter()
        .filter(|e| current - e.value().created_at > OFFER_TTL_SECONDS)
        .map(|e| e.key().clone())
        .collect();
    for k in expired {
        state.active_loans.remove(&k);
    }
}

fn validate_loan_params(amount: i64, percent: i64, term_days: i64) -> Option<String> {
    if amount < MIN_LOAN_AMOUNT {
        return Some(format!("Сумма кредита должна быть не меньше {MIN_LOAN_AMOUNT}."));
    }
    if amount > MAX_LOAN_AMOUNT {
        return Some(format!(
            "Сумма кредита слишком большая (максимум {}).",
            format_spaces(MAX_LOAN_AMOUNT)
        ));
    }
    if percent < MIN_PERCENT {
        return Some("Процент по кредиту не может быть отрицательным.".into());
    }
    if percent > MAX_PERCENT {
        return Some(format!("Процент слишком велик (максимум {MAX_PERCENT}%)."));
    }
    if term_days < MIN_TERM_DAYS {
        return Some(format!("Срок кредита должен быть не меньше {MIN_TERM_DAYS} дн."));
    }
    if term_days > MAX_TERM_DAYS {
        return Some(format!("Срок кредита слишком велик (максимум {MAX_TERM_DAYS} дн.)."));
    }
    None
}

// ───────────────────────── /credit | кредит ─────────────────────────
pub async fn cmd_credit(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    cleanup_expired_offers(state);
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let lender_id = user.id;

    let Ok(data) = state.user_mgr.get_user_data(chat_id, lender_id, None, None).await else {
        return;
    };
    if !data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot.send_html(chat_id, "❌ Только банкиры могут выдавать кредиты.").await;
        return;
    }

    let sick = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, lender_id, Some(&data)).await;
    if sick.iter().any(|d| d == "hepatitis") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Гепатит</b>: Вы лежите в больнице. Выдача кредитов сейчас невозможна.",
            )
            .await;
        return;
    }

    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(
                chat_id,
                "Сделайте реплай на сообщение игрока, которому хотите выдать кредит.",
            )
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };

    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if args.len() < 3 {
        let _ = bot
            .send_html(
                chat_id,
                "Использование: <code>кредит [сумма] [%] [срок в днях]</code>\n\
                 Пример: <code>кредит 1000 10 7</code>\n\n\
                 Вы можете добавить поручителя: <code>кредит [сумма] [%] [срок] [ID_поручителя]</code>",
            )
            .await;
        return;
    }

    let borrower_id = target.id;
    if lender_id == borrower_id {
        let _ = bot.send_html(chat_id, "Самому себе кредит выдать нельзя.").await;
        return;
    }
    if target.is_bot {
        let _ = bot.send_html(chat_id, "Ботам кредиты не нужны.").await;
        return;
    }

    let (Ok(amount), Ok(percent), Ok(term_days)) = (
        args[0].parse::<i64>(),
        args[1].parse::<i64>(),
        args[2].parse::<i64>(),
    ) else {
        let _ = bot.send_html(chat_id, "Сумма, процент и срок должны быть числами.").await;
        return;
    };
    if let Some(err) = validate_loan_params(amount, percent, term_days) {
        let _ = bot.send_html(chat_id, format!("❌ {err}")).await;
        return;
    }

    let guarantor_id = if args.len() >= 4 {
        let Ok(gid) = args[3].parse::<i64>() else {
            let _ = bot.send_html(chat_id, "ID поручителя должен быть числом.").await;
            return;
        };
        if gid == borrower_id {
            let _ = bot
                .send_html(chat_id, "Заёмщик не может быть поручителем самому себе.")
                .await;
            return;
        }
        Some(gid)
    } else {
        None
    };

    let Some(bank_data) = get_bank_info(state, chat_id, &lender_id.to_string()).await else {
        let _ = bot
            .send_html(
                chat_id,
                "❌ У вас ещё не создан банк. Создайте его командой <code>создать банк [Название]</code>.",
            )
            .await;
        return;
    };
    let bank_capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    if bank_capital < amount {
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "❌ В капитале вашего банка недостаточно средств!\nТребуется: <b>{}</b>, доступно: <b>{}</b>.",
                    format_spaces(amount),
                    format_spaces(bank_capital)
                ),
            )
            .await;
        return;
    }

    let short_id = format!("{:08x}", (now_secs() * 1_000_000.0) as u64 & 0xffff_ffff);
    let loan_id = format!("bk_{short_id}");
    state.active_loans.insert(
        loan_id,
        LoanOffer {
            amount,
            percent,
            term_days,
            chat_id,
            lender_id,
            borrower_id,
            guarantor_id,
            created_at: now_secs() as i64,
        },
    );

    let kb = InlineKeyboardBuilder::new()
        .button("Взять кредит 🤝", format!("bk_yes_{short_id}"))
        .button("Отказаться ❌", format!("bk_no_{short_id}"))
        .adjust(2)
        .as_markup();

    let total_return = calc_total_debt(amount, percent);
    let interest = calc_interest(amount, percent);
    let bank_name = escape_html(bank_data.get("name").and_then(|v| v.as_str()).unwrap_or("Неизвестный Банк"));

    let borrower_data = state
        .user_mgr
        .get_user_data(chat_id, borrower_id, Some(&target.full_name()), target.username.as_deref())
        .await
        .ok()
        .unwrap_or(Value::Null);
    let score = get_credit_score(&borrower_data);
    let g_text = guarantor_id
        .map(|g| format!("\nПоручитель (ID): <code>{g}</code>"))
        .unwrap_or_default();

    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "💸 <b>Кредитный договор с банком «{bank_name}»!</b>\n\n\
                     Заёмщик: <b>{}</b> ({} — {score}){g_text}\n\n\
                     💰 Тело кредита: <b>{}</b> сыроежек\n\
                     📊 Ставка: <b>{percent}%</b> (переплата <b>{}</b>)\n\
                     ⏳ Срок: <b>{term_days}</b> дн.\n\
                     💵 Итого к возврату: <b>{}</b> сыроежек.\n\n\
                     Заёмщик, согласны с условиями?",
                    escape_html(&target.full_name()),
                    credit_score_label(score),
                    format_spaces(amount),
                    format_spaces(interest),
                    format_spaces(total_return),
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cb_bank_loan(state: &Arc<AppState>, bot: &BotClient, cb: &CallbackQuery) {
    cleanup_expired_offers(state);
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.splitn(3, '_').collect();
    if parts.len() < 3 {
        let _ = bot.answer_callback_query(&cb.id, Some("Некорректные данные кнопки."), true).await;
        return;
    }
    let action = parts[1];
    let short_id = parts[2];
    let loan_id = format!("bk_{short_id}");

    let Some(peek) = state.active_loans.get(&loan_id).map(|e| e.value().clone()) else {
        let _ = bot.answer_callback_query(&cb.id, Some("Это предложение устарело."), true).await;
        return;
    };
    let Some(msg) = &cb.message else { return };

    if cb.from.id != peek.borrower_id && !(action == "no" && cb.from.id == peek.lender_id) {
        let _ = bot.answer_callback_query(&cb.id, Some("Это предлагают не тебе!"), true).await;
        return;
    }

    let Some((_, info)) = state.active_loans.remove(&loan_id) else {
        let _ = bot.answer_callback_query(&cb.id, Some("Это предложение устарело."), true).await;
        return;
    };

    if action == "no" {
        let txt = if cb.from.id == info.lender_id {
            "❌ Банкир отозвал предложение по кредиту."
        } else {
            "❌ Клиент отказался брать кредит."
        };
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(msg.chat.id, msg.message_id, txt))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    let eff_cid = state.user_mgr.resolve_chat_id(info.chat_id, info.lender_id);
    let total_debt = calc_total_debt(info.amount, info.percent);
    // Lock bank BEFORE user to keep global lock order invariant.
    let bank_lock = state.get_bank_lock(eff_cid, info.lender_id);
    let _bg = bank_lock.lock().await;

    let Some(bank_data) = get_bank_info(state, eff_cid, &info.lender_id.to_string()).await else {
        drop(_bg);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(msg.chat.id, msg.message_id, "❌ Ошибка: Банк не найден."))
            .await;
        return;
    };
    let cap = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    if cap < info.amount {
        drop(_bg);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                msg.chat.id,
                msg.message_id,
                "❌ Ошибка: У банка недостаточно капитала.",
            ))
            .await;
        return;
    }

    let lock = state.user_mgr.get_user_lock(eff_cid, info.borrower_id);
    let _guard = lock.lock().await;
    let Ok(mut b_data) = state
        .user_mgr
        .get_user_data_locked(eff_cid, info.borrower_id, None, None)
        .await
    else {
        return;
    };
    if b_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        drop(_guard);
        drop(_bg);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                msg.chat.id,
                msg.message_id,
                "❌ Заёмщик заблокирован и не может брать кредиты.",
            ))
            .await;
        return;
    }

    let mut due_date = (now_secs() as i64) + info.term_days * 86_400;
    let mut debts = b_data
        .get("debts")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let mut debt_key = build_bank_debt_key(info.lender_id, due_date, info.guarantor_id, info.amount);
    // Avoid colliding keys on same-second approvals so per-loan principal suffix stays unique
    while debts.contains_key(&debt_key) {
        due_date += 1;
        debt_key = build_bank_debt_key(info.lender_id, due_date, info.guarantor_id, info.amount);
    }

    let cur_bal = b_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let Some(new_bal) = cur_bal.checked_add(info.amount) else {
        drop(_guard);
        drop(_bg);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                msg.chat.id,
                msg.message_id,
                "❌ Переполнение баланса заёмщика.",
            ))
            .await;
        return;
    };
    debts.insert(debt_key, json!(total_debt));
    let score = get_credit_score(&b_data);
    b_data["balance"] = json!(new_bal);
    b_data["debts"] = Value::Object(debts);
    b_data["credit_score"] = json!(score);
    record_unsettled_transfer(&mut b_data, info.amount);

    state.user_mgr.set_in_cache(eff_cid, info.borrower_id, b_data).await;
    state.user_mgr.mark_dirty(eff_cid, info.borrower_id);
    drop(_guard);
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, info.borrower_id).await;

    let mut m = Map::new();
    m.insert("capital".into(), json!(cap - info.amount));
    create_or_update_bank(state, eff_cid, info.lender_id, m).await;
    invalidate_bank_cache(state, eff_cid, Some(info.lender_id), None);
    drop(_bg);

    let _ = bot.answer_callback_query(&cb.id, None, false).await;
    let _ = bot
        .edit_message_text(EditMessageTextParams::new(
            msg.chat.id,
            msg.message_id,
            format!(
                "🤝 Кредит оформлен на <b>{}</b> дн.!\n\
                 💰 Получено: <b>{}</b> сыроежек.\n\
                 💵 Долг банку: <b>{}</b> сыроежек.",
                info.term_days,
                format_spaces(info.amount),
                format_spaces(total_debt),
            ),
        ))
        .await;
}

// ───────────────────────── выплатить | вернуть ─────────────────────────
pub async fn cmd_repay(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let borrower_id = user.id;

    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(chat_id, "Сделай реплай на кредитора (или банкира), которому возвращаешь долг.")
            .await;
        return;
    };
    let Some(lender_user) = &reply.from else { return };
    let lender_id = lender_user.id;
    if borrower_id == lender_id {
        let _ = bot.send_html(chat_id, "❌ Нельзя возвращать долг самому себе.").await;
        return;
    }

    let Some(amt_str) = raw_args.split_whitespace().next() else {
        let _ = bot
            .send_html(chat_id, "Укажи сумму: <code>выплатить [сумма]</code>")
            .await;
        return;
    };
    let Ok(amount) = amt_str.parse::<i64>() else {
        let _ = bot.send_html(chat_id, "Сумма должна быть целым числом.").await;
        return;
    };
    if amount <= 0 {
        let _ = bot.send_html(chat_id, "Сумма должна быть больше нуля.").await;
        return;
    }

    let (id1, id2) = state.user_mgr.ordered_user_pair(chat_id, borrower_id, lender_id);
    let lock1 = state.user_mgr.get_user_lock(chat_id, id1);
    let lock2 = state.user_mgr.get_user_lock(chat_id, id2);
    let _g1 = lock1.lock().await;
    let _g2 = lock2.lock().await;

    let Ok(mut b_data) = state.user_mgr.get_user_data_locked(chat_id, borrower_id, None, None).await else {
        return;
    };
    let mut debts = b_data
        .get("debts")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let Some(target_key) = find_debt_key(&debts, lender_id) else {
        let _ = bot.send_html(chat_id, "Ты ничего не должен этому человеку/банку.").await;
        return;
    };

    let mut current_debt = debts.get(&target_key).and_then(|v| v.as_i64()).unwrap_or(0);
    if current_debt <= 0 {
        let _ = bot.send_html(chat_id, "Долг уже выплачен или не существует.").await;
        return;
    }

    let is_bank_debt = target_key.starts_with(BANK_DEBT_PREFIX);
    let current_time = now_secs() as i64;
    let mut discount = 0_i64;
    let mut banker_commission = 0_i64;

    if is_bank_debt {
        if let Some(parsed) = parse_bank_debt_key(&target_key) {
            let mut potential_discount = 0_i64;
            if parsed.due_date - current_time > EARLY_REPAY_MIN_SECONDS {
                potential_discount = ((current_debt - parsed.principal) as f64 * EARLY_REPAY_DISCOUNT_RATE) as i64;
                potential_discount = potential_discount.max(0);
            }
            if amount >= current_debt - potential_discount {
                discount = potential_discount;
                current_debt -= discount;
                let profit_margin = current_debt - parsed.principal;
                if profit_margin > 0 {
                    banker_commission = (profit_margin as f64 * BANKER_COMMISSION_RATE) as i64;
                }
            }
        }
    }

    let balance = b_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let repay_amount = amount.min(current_debt);
    if balance < repay_amount {
        let _ = bot.send_html(chat_id, "❌ Ошибка: У тебя нет столько денег на балансе.").await;
        return;
    }

    let rem_debt = current_debt - repay_amount;
    let mut fully_repaid = false;
    let mut rating_msg = String::new();
    let mut credit_score = get_credit_score(&b_data);

    if rem_debt <= 0 {
        debts.remove(&target_key);
        fully_repaid = true;
        if is_bank_debt {
            let new_score = (credit_score + SCORE_REWARD_ON_REPAY).clamp(MIN_CREDIT_SCORE, MAX_CREDIT_SCORE);
            if new_score != credit_score {
                rating_msg = format!("\n📈 Ваш кредитный рейтинг повышен до <b>{new_score}</b>!");
            }
            credit_score = new_score;
        }
    } else {
        debts.insert(target_key.clone(), json!(rem_debt));
    }

    b_data["balance"] = json!(balance - repay_amount);
    b_data["debts"] = Value::Object(debts);
    b_data["credit_score"] = json!(credit_score);
    state.user_mgr.set_in_cache(chat_id, borrower_id, b_data).await;
    state.user_mgr.mark_dirty(chat_id, borrower_id);

    if is_bank_debt {
        if let Some(bank_data) = get_bank_info(state, chat_id, &lender_id.to_string()).await {
            let cap = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
            let mut m = Map::new();
            m.insert("capital".into(), json!(cap + repay_amount - banker_commission));
            create_or_update_bank(state, chat_id, lender_id, m).await;
            if banker_commission > 0 {
                if let Ok(mut l_data) = state.user_mgr.get_user_data_locked(chat_id, lender_id, None, None).await {
                    let l_bal = l_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
                    l_data["balance"] = json!(l_bal + banker_commission);
                    state.user_mgr.set_in_cache(chat_id, lender_id, l_data).await;
                    state.user_mgr.mark_dirty(chat_id, lender_id);
                }
            }
        } else if let Ok(mut l_data) = state.user_mgr.get_user_data_locked(chat_id, lender_id, None, None).await {
            let l_bal = l_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
            l_data["balance"] = json!(l_bal + repay_amount);
            state.user_mgr.set_in_cache(chat_id, lender_id, l_data).await;
            state.user_mgr.mark_dirty(chat_id, lender_id);
        }
        invalidate_bank_cache(state, chat_id, Some(lender_id), None);
    } else if let Ok(mut l_data) = state.user_mgr.get_user_data_locked(chat_id, lender_id, None, None).await {
        let l_bal = l_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        l_data["balance"] = json!(l_bal + repay_amount);
        state.user_mgr.set_in_cache(chat_id, lender_id, l_data).await;
        state.user_mgr.mark_dirty(chat_id, lender_id);
    }

    drop(_g2);
    drop(_g1);
    let _ = state.user_mgr.flush_user_cache_immediately(chat_id, borrower_id).await;
    let _ = state.user_mgr.flush_user_cache_immediately(chat_id, lender_id).await;

    let discount_msg = if discount > 0 {
        format!("\n🎁 <i>Скидка за досрочное погашение: -{} сыр.</i>", format_spaces(discount))
    } else {
        String::new()
    };
    let commission_msg = if banker_commission > 0 {
        format!("\n💼 <i>Комиссия банкира: {} сыр.</i>", format_spaces(banker_commission))
    } else {
        String::new()
    };
    let status_msg = if fully_repaid {
        "\n🎉 <b>Долг полностью закрыт!</b>"
    } else {
        ""
    };

    let _ = bot
        .send_html(
            chat_id,
            format!(
                "✅ Ты вернул <b>{}</b> сыроежек кредитору.{discount_msg}{commission_msg}\n\
                 Остаток долга: <b>{}</b> сыроежек.{rating_msg}{status_msg}",
                format_spaces(repay_amount),
                format_spaces(rem_debt.max(0)),
            ),
        )
        .await;
}

// ───────────────────────── мои долги / рейтинг / калькулятор / выданные ─────────────────────────
pub async fn cmd_my_debts(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Ok(data) = state.user_mgr.get_user_data(chat_id, user.id, None, None).await else {
        return;
    };
    let debts = data
        .get("debts")
        .and_then(|v| v.as_object())
        .map(|m| {
            m.iter()
                .filter(|(_, v)| v.as_i64().unwrap_or(0) > 0)
                .map(|(k, v)| (k.clone(), v.as_i64().unwrap_or(0)))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    if debts.is_empty() {
        let _ = bot
            .send_html(chat_id, "✨ У тебя нет долгов. Чистая кредитная история!")
            .await;
        return;
    }

    let current = now_secs() as i64;
    let mut lines = vec![String::from("📋 <b>Твои долги:</b>\n")];
    let mut total = 0_i64;
    let mut overdue_count = 0_i64;

    for (idx, (key, amt)) in debts.iter().enumerate() {
        total += *amt;
        if let Some(parsed) = parse_bank_debt_key(key) {
            let time_str = if parsed.due_date > 0 && current > parsed.due_date {
                overdue_count += 1;
                "⚠️ <b>ПРОСРОЧЕНО</b>".to_string()
            } else {
                format!("осталось {}", humanize_seconds(parsed.due_date - current))
            };
            lines.push(format!(
                "{}. 🏦 Банк (кредитор <code>{}</code>): <b>{}</b> сыр. — {time_str}",
                idx + 1,
                parsed.lender_id,
                format_spaces(*amt)
            ));
        } else {
            lines.push(format!(
                "{}. 👤 Игрок <code>{key}</code>: <b>{}</b> сыр.",
                idx + 1,
                format_spaces(*amt)
            ));
        }
    }

    lines.push(format!("\n💵 <b>Всего долгов:</b> {} сыроежек.", format_spaces(total)));
    if overdue_count > 0 {
        lines.push(format!("⚠️ <b>Просрочено долгов:</b> {overdue_count}"));
    }
    let score = get_credit_score(&data);
    lines.push(format!(
        "📊 <b>Кредитный рейтинг:</b> {} ({score})",
        credit_score_label(score)
    ));
    let _ = bot.send_html(chat_id, lines.join("\n")).await;
}

pub async fn cmd_credit_score(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let target = message
        .reply_to_message
        .as_ref()
        .and_then(|r| r.from.as_ref())
        .filter(|u| !u.is_bot)
        .unwrap_or(user);
    let chat_id = message.chat.id;
    let Ok(data) = state.user_mgr.get_user_data(chat_id, target.id, None, None).await else {
        return;
    };
    let score = get_credit_score(&data);
    let active_debts: i64 = data
        .get("debts")
        .and_then(|v| v.as_object())
        .map(|m| m.values().map(|v| v.as_i64().unwrap_or(0).max(0)).sum())
        .unwrap_or(0);

    let _ = bot
        .send_html(
            chat_id,
            format!(
                "📊 <b>Кредитный рейтинг игрока {}</b>\n\n\
                 Рейтинг: {} — <b>{score}</b> (из {MAX_CREDIT_SCORE})\n\
                 Активных долгов: <b>{}</b> сыроежек.\n\n\
                 <i>Своевременно погашайте кредиты, чтобы повышать рейтинг!</i>",
                escape_html(&target.full_name()),
                credit_score_label(score),
                format_spaces(active_debts),
            ),
        )
        .await;
}

pub async fn cmd_loan_calculator(bot: &BotClient, message: &Message, raw_args: &str) {
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if args.len() < 2 {
        let _ = bot
            .send_html(
                message.chat.id,
                "🧮 <b>Кредитный калькулятор</b>\n\n\
                 Использование: <code>калькулятор [сумма] [%] [срок]</code>\n\
                 Пример: <code>калькулятор 1000 15 14</code>",
            )
            .await;
        return;
    }
    let (Ok(amount), Ok(percent)) = (args[0].parse::<i64>(), args[1].parse::<i64>()) else {
        let _ = bot
            .send_html(message.chat.id, "Сумма, процент и срок должны быть числами.")
            .await;
        return;
    };
    let term_days = args.get(2).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    if amount <= 0 || percent < 0 {
        let _ = bot
            .send_html(message.chat.id, "Некорректные значения для расчёта.")
            .await;
        return;
    }
    let total = calc_total_debt(amount, percent);
    let interest = calc_interest(amount, percent);
    let early_discount = ((interest as f64) * EARLY_REPAY_DISCOUNT_RATE) as i64;
    let total_with_discount = total - early_discount;
    let term_line = if term_days > 0 {
        format!("⏳ Срок: <b>{term_days}</b> дн.\n")
    } else {
        String::new()
    };

    let _ = bot
        .send_html(
            message.chat.id,
            format!(
                "🧮 <b>Расчёт кредита</b>\n\n\
                 💰 Тело: <b>{}</b> сыроежек\n\
                 📊 Ставка: <b>{percent}%</b>\n{term_line}\
                 ➕ Переплата: <b>{}</b>\n\
                 💵 Итого к возврату: <b>{}</b>\n\n\
                 🎁 При досрочном погашении:\n   Скидка: <b>{}</b>\n   К возврату: <b>{}</b>",
                format_spaces(amount),
                format_spaces(interest),
                format_spaces(total),
                format_spaces(early_discount),
                format_spaces(total_with_discount),
            ),
        )
        .await;
}

pub async fn cmd_issued_loans(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Ok(data) = state.user_mgr.get_user_data(chat_id, user.id, None, None).await else {
        return;
    };
    if !data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot.send_html(chat_id, "❌ Эта команда доступна только банкирам.").await;
        return;
    }
    let Some(bank_data) = get_bank_info(state, chat_id, &user.id.to_string()).await else {
        let _ = bot
            .send_html(
                chat_id,
                "❌ У вас ещё не создан банк. Создайте его командой <code>создать банк [Название]</code>.",
            )
            .await;
        return;
    };
    let bank_name = escape_html(bank_data.get("name").and_then(|v| v.as_str()).unwrap_or("Неизвестный Банк"));
    let cap = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🏦 <b>Банк «{bank_name}»</b>\n\n💰 Капитал: <b>{}</b> сыроежек\n\n\
                 <i>Используйте</i> <code>кредит [сумма] [%] [срок]</code> <i>реплаем на игрока, чтобы выдать кредит.</i>",
                format_spaces(cap)
            ),
        )
        .await;
}

pub async fn cmd_loan_help(bot: &BotClient, message: &Message) {
    let _ = bot
        .send_html(
            message.chat.id,
            format!(
                "📚 <b>Справка по кредитной системе</b>\n\n\
                 <b>Для банкиров:</b>\n\
                 • <code>кредит [сумма] [%] [срок] [ID_поручителя?]</code> — выдать кредит (реплаем)\n\
                 • <code>выданные кредиты</code> — информация о вашем банке\n\n\
                 <b>Для заёмщиков:</b>\n\
                 • <code>выплатить [сумма]</code> — погасить долг (реплаем на кредитора)\n\
                 • <code>мои долги</code> — список ваших долгов\n\
                 • <code>рейтинг</code> — ваш кредитный рейтинг\n\n\
                 <b>Общее:</b>\n\
                 • <code>калькулятор [сумма] [%] [срок]</code> — расчёт кредита\n\n\
                 💡 <i>Досрочное погашение даёт скидку {}% от процентов и повышает рейтинг!</i>",
                (EARLY_REPAY_DISCOUNT_RATE * 100.0) as i64
            ),
        )
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debt_key_roundtrip_and_sorting() {
        let key1 = build_bank_debt_key(777, 2_000_000_000, Some(999), 5000);
        let parsed = parse_bank_debt_key(&key1).unwrap();
        assert_eq!(parsed.lender_id, 777);
        assert_eq!(parsed.due_date, 2_000_000_000);
        assert_eq!(parsed.guarantor_id, Some(999));
        assert_eq!(parsed.principal, 5000);

        let key2 = build_bank_debt_key(777, 1_900_000_000, None, 1000);
        let mut debts = Map::new();
        debts.insert(key1, json!(5500));
        debts.insert(key2.clone(), json!(1100));
        assert_eq!(find_debt_key(&debts, 777), Some(key2));
        assert_eq!(calc_total_debt(1000, 15), 1150);
    }
}
