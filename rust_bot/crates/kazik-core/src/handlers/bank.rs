use std::sync::Arc;

use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageCaptionParams, EditMessageTextParams,
    InlineKeyboardBuilder, InlineKeyboardMarkup, Message, SendMessageParams,
};
use rand::Rng;
use serde_json::{json, Map, Value};

use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::shabby_bank::{
    check_and_apply_shabby_decay, execute_shabby_repair, format_shabby_bank_stats,
    format_wadiya_relocation_announcement, get_shabby_bank_kb, get_shabby_guide_kb,
    get_shabby_guide_text, is_shabby_bank, load_shabby_bank_image,
};
use crate::seasons::get_season_string;
use crate::state::{AppState, IncassSession};
use crate::utils::format_spaces;

pub const MIN_DEPOSIT_RATE: f64 = 3.0;
pub const MAX_DEPOSIT_RATE: f64 = 13.0;
pub const DEFAULT_DEPOSIT_RATE: f64 = 3.0;
pub const OFFSHORE_PRICE: i64 = 500_000;

const INCASS_COOLDOWN: i64 = 18_000;
const INCASS_MIN_CAPITAL: i64 = 1_000_000;
const INCASS_MIN_BALANCE: i64 = 500_000;
const INCASS_BASE_RISK: i64 = 15;
const INCASS_MIN_RISK: i64 = 5;
const INCASS_MAX_RISK: i64 = 100;
const INCASS_REWARD_MIN: i64 = 400_000;
const INCASS_REWARD_MAX: i64 = 1_000_000;
const INCASS_PENALTY_MIN: i64 = 600_000;
const INCASS_PENALTY_MAX: i64 = 1_000_000;
const INCASS_BANKER_BASE_CUT: f64 = 0.20;
const INCASS_BANKER_LVL_CUT: f64 = 0.05;

const AUDIT_COOLDOWN: i64 = 3600;
const AUDIT_MIN_TARGET_BALANCE: i64 = 1000;
const AUDIT_SUCCESS_CHANCE: f64 = 0.25;
const AUDIT_CONFISCATE_RATE: f64 = 0.10;
const AUDIT_CONFISCATE_MAX: i64 = 1_000_000;
const AUDIT_FAIL_PENALTY: i64 = 200_000;

const FORGE_COOLDOWN: i64 = 36_000;
const FORGE_AMOUNT: i64 = 7_000_000;
const FORGE_AUDIT_DURATION: i64 = 7200;
const FORGE_AUDIT_FINE_CHANCE: f64 = 0.10;
const FORGE_AUDIT_FINE: i64 = 15_000_000;

const INVEST_MIN_CAPITAL: i64 = 5_000_000;
const INVEST_RATIO: f64 = 0.30;
const INVEST_MAX_STAKE: i64 = 25_000_000;
const INVEST_COOLDOWN: i64 = 900;
const INVEST_LOSS_RATIO: f64 = 0.80;

const MAX_UPGRADE_LEVEL: i64 = 5;

fn upgrade_cfg(key: &str) -> Option<(&'static str, i64, &'static str)> {
    match key {
        "armor" => Some(("upgrade_armor", 10_000_000, "Броневики")),
        "earn" => Some(("upgrade_earnings", 12_000_000, "Вместимость")),
        "banker" => Some(("upgrade_banker", 20_000_000, "Доля банкира")),
        "market" => Some(("upgrade_marketing", 15_000_000, "Маркетинг")),
        "sec" => Some(("upgrade_security", 15_000_000, "Охрана сейфа")),
        _ => None,
    }
}

fn invest_cfg(key: &str) -> Option<(f64, f64, &'static str)> {
    match key {
        "safe" => Some((0.95, 0.07, "Гос. Облигации")),
        "mid" => Some((0.55, 0.35, "Венчурный Фонд")),
        "risk" => Some((0.22, 1.10, "Крипто-Арбитраж")),
        _ => None,
    }
}

fn lobby_cfg(key: &str) -> Option<(i64, i64, &'static str)> {
    match key {
        "golden" => Some((15_000_000, 4, "Золотой Век")),
        "tax" => Some((10_000_000, 6, "Налоговый Рай")),
        "work" => Some((12_000_000, 4, "Индустриализация")),
        "crime" => Some((20_000_000, 3, "Криминальная Амнистия")),
        _ => None,
    }
}

pub fn clean_bank_name(text: &str) -> String {
    text.to_lowercase()
        .replace('ё', "йо")
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_')
        .collect()
}

pub fn levenshtein(s1: &str, s2: &str) -> usize {
    let a: Vec<char> = s1.chars().collect();
    let b: Vec<char> = s2.chars().collect();
    if a.len() < b.len() {
        return levenshtein(s2, s1);
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, &c1) in a.iter().enumerate() {
        let mut curr = vec![i + 1];
        for (j, &c2) in b.iter().enumerate() {
            let ins = prev[j + 1] + 1;
            let del = curr[j] + 1;
            let sub = prev[j] + usize::from(c1 != c2);
            curr.push(ins.min(del).min(sub));
        }
        prev = curr;
    }
    prev[b.len()]
}

pub fn is_name_match(search: &str, target: &str) -> bool {
    let s = clean_bank_name(search);
    let t = clean_bank_name(target);
    if s.is_empty() || t.is_empty() {
        return false;
    }
    if s.contains(&t) || t.contains(&s) || s.starts_with(&t) || t.starts_with(&s) {
        return true;
    }
    if s.chars().count() >= 3 && t.chars().count() >= 3 {
        let max_len = s.chars().count().max(t.chars().count());
        let max_allowed = if max_len <= 8 { 2 } else { 3 };
        if levenshtein(&s, &t) <= max_allowed {
            return true;
        }
    }
    false
}

fn bank_id_matches(b_data: &Value, search_lower: &str) -> bool {
    let bid_str = b_data
        .get("banker_id")
        .and_then(|v| v.as_i64().map(|x| x.to_string()).or_else(|| v.as_str().map(ToString::to_string)))
        .unwrap_or_default()
        .to_lowercase();
    if bid_str == search_lower {
        return true;
    }
    if let Some(co) = b_data.get("co_bankers").and_then(|v| v.as_array()) {
        for x in co {
            let s = x
                .as_i64()
                .map(|n| n.to_string())
                .or_else(|| x.as_str().map(ToString::to_string))
                .unwrap_or_default()
                .to_lowercase();
            if s == search_lower {
                return true;
            }
        }
    }
    false
}

pub fn set_bank_in_cache(state: &AppState, chat_id: i64, identifier: &str, data: &Value) {
    let banker_id = data
        .get("banker_id")
        .and_then(|v| v.as_i64().map(|x| x.to_string()).or_else(|| v.as_str().map(ToString::to_string)))
        .unwrap_or_else(|| identifier.to_string());
    state
        .bank_cache
        .insert((chat_id, banker_id.to_lowercase()), data.clone());
    if let Some(name) = data.get("name").and_then(|v| v.as_str()) {
        if !name.is_empty() {
            state
                .bank_cache
                .insert((chat_id, name.to_lowercase()), data.clone());
        }
    }
}

pub fn invalidate_bank_cache(
    state: &AppState,
    chat_id: i64,
    banker_id: Option<i64>,
    name: Option<&str>,
) {
    let chat_id = if let Some(bid) = banker_id {
        state.user_mgr.resolve_chat_id(chat_id, bid)
    } else {
        chat_id
    };
    if let Some(bid) = banker_id {
        let target_bid = bid.to_string();
        state.bank_cache.remove(&(chat_id, target_bid.clone()));
        let keys_to_drop: Vec<(i64, String)> = state
            .bank_cache
            .iter()
            .filter_map(|e| {
                if e.key().0 != chat_id {
                    return None;
                }
                let eb = e
                    .value()
                    .get("banker_id")
                    .and_then(|v| v.as_i64().map(|n| n.to_string()).or_else(|| v.as_str().map(ToString::to_string)))
                    .unwrap_or_default();
                if eb == target_bid {
                    Some(e.key().clone())
                } else {
                    None
                }
            })
            .collect();
        for k in keys_to_drop {
            state.bank_cache.remove(&k);
        }
    }
    if let Some(n) = name {
        if !n.is_empty() {
            state.bank_cache.remove(&(chat_id, n.to_lowercase()));
        }
    }
}

pub async fn get_bank_info(state: &AppState, chat_id: i64, identifier: &str) -> Option<Value> {
    let search_str = identifier.trim();
    if search_str.is_empty() {
        return None;
    }
    let eff_cid = if chat_id > 0 {
        if let Ok(uid) = search_str.parse::<i64>() {
            state.user_mgr.resolve_chat_id(chat_id, uid)
        } else {
            chat_id
        }
    } else {
        chat_id
    };
    let search_lower = search_str.to_lowercase();

    for entry in state.bank_cache.iter() {
        if entry.key().0 == eff_cid {
            let b_data = entry.value();
            let b_name = b_data.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if bank_id_matches(b_data, &search_lower) || is_name_match(search_str, b_name) {
                return Some(b_data.clone());
            }
        }
    }

    if let Ok(uid) = search_str.parse::<i64>() {
        if let Ok(u_data) = state.user_mgr.get_user_data(eff_cid, uid, None, None).await {
            if let Some(parent_bid) = u_data.get("co_banker_of").and_then(|v| v.as_i64()) {
                let path = format!("chats/{eff_cid}/banks/{parent_bid}");
                if let Ok(Some(mut doc)) = state.db.get_doc(&path).await {
                    doc["banker_id"] = json!(parent_bid);
                    set_bank_in_cache(state, eff_cid, &parent_bid.to_string(), &doc);
                    return Some(doc);
                }
            }
        }
        let path = format!("chats/{eff_cid}/banks/{uid}");
        if let Ok(Some(mut doc)) = state.db.get_doc(&path).await {
            doc["banker_id"] = json!(uid);
            set_bank_in_cache(state, eff_cid, &uid.to_string(), &doc);
            return Some(doc);
        }
    }

    let col = format!("chats/{eff_cid}/banks");
    if let Ok(docs) = state.db.list_collection(&col).await {
        for (doc_id, mut b_data) in docs.clone() {
            if let Ok(n) = doc_id.parse::<i64>() {
                b_data["banker_id"] = json!(n);
            } else {
                b_data["banker_id"] = json!(doc_id);
            }
            set_bank_in_cache(state, eff_cid, &doc_id, &b_data);
        }
        for (doc_id, mut b_data) in docs.clone() {
            if let Ok(n) = doc_id.parse::<i64>() {
                b_data["banker_id"] = json!(n);
            }
            if bank_id_matches(&b_data, &search_lower) {
                return Some(b_data);
            }
        }
        for (doc_id, mut b_data) in docs.clone() {
            if let Ok(n) = doc_id.parse::<i64>() {
                b_data["banker_id"] = json!(n);
            }
            let b_name = b_data.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !b_name.is_empty() && is_name_match(search_str, b_name) {
                return Some(b_data);
            }
        }
        if docs.len() == 1 && matches!(search_lower.as_str(), "" | "банк" | "bank" | "мой банк" | "default") {
            let (doc_id, mut b_data) = docs.into_iter().next().unwrap();
            if let Ok(n) = doc_id.parse::<i64>() {
                b_data["banker_id"] = json!(n);
            }
            return Some(b_data);
        }
    }

    state
        .bank_cache
        .get(&(eff_cid, search_lower))
        .map(|v| v.value().clone())
}

pub async fn create_or_update_bank(
    state: &AppState,
    chat_id: i64,
    banker_id: i64,
    updates: Map<String, Value>,
) {
    let chat_id = state.user_mgr.resolve_chat_id(chat_id, banker_id);
    let mut current = get_bank_info(state, chat_id, &banker_id.to_string())
        .await
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    for (k, v) in &updates {
        current.insert(k.clone(), v.clone());
    }
    current.insert("banker_id".into(), json!(banker_id));
    let full_val = Value::Object(current);
    set_bank_in_cache(state, chat_id, &banker_id.to_string(), &full_val);

    let path = format!("chats/{chat_id}/banks/{banker_id}");
    let _ = state.db.set_doc(&path, Value::Object(updates), true).await;
}

fn is_user_bank_owner(bank_data: &Value, banker_id: i64, caller_id: i64) -> bool {
    if caller_id == banker_id {
        return true;
    }
    bank_data
        .get("co_bankers")
        .and_then(|v| v.as_array())
        .is_some_and(|arr| {
            arr.iter().any(|x| {
                x.as_i64()
                    .or_else(|| x.as_str().and_then(|s| s.parse::<i64>().ok()))
                    == Some(caller_id)
            })
        })
}

fn is_all_kw(s: &str) -> bool {
    matches!(s.trim().to_lowercase().as_str(), "all" | "всё" | "все")
}

async fn process_deposit_in_memory(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    target_banker_id: i64,
    mut amount: i64,
) -> Result<(i64, i64), String> {
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    // Lock bank BEFORE user to keep global lock order invariant.
    let bank_lock = state.get_bank_lock(eff_cid, target_banker_id);
    let _bank_guard = bank_lock.lock().await;

    let Some(bank_data) = get_bank_info(state, eff_cid, &target_banker_id.to_string()).await else {
        return Err("Банк не найден.".into());
    };
    if is_shabby_bank(Some(&bank_data), Some(target_banker_id)) {
        if !bank_data.get("power_grid").and_then(|v| v.as_bool()).unwrap_or(true) {
            return Err("❌ В высотке «Вадия VIP-Банк» блэкаут на 88-м этаже! Приём вкладов на стопе, пока магнат не врубит генератор!".into());
        }
        if bank_data.get("durability").and_then(|v| v.as_i64()).unwrap_or(100) <= 15 {
            return Err("❌ Шпиль «Aladeen Oil Tower» затупился! Аладин опечатал кассу до заточки фасада!".into());
        }
        if bank_data.get("babki_queue").and_then(|v| v.as_i64()).unwrap_or(20) >= 85 {
            return Err("❌ Парковку у высотки наглухо перекрыли шейхи на золотых Геликах! Сначала угостите их коктейлями!".into());
        }
    }

    let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
    let _guard = lock.lock().await;

    let mut u_data = state
        .user_mgr
        .get_user_data_locked(eff_cid, user_id, None, None)
        .await
        .map_err(|_| "Ошибка чтения данных пользователя.".to_string())?;
    let current_balance = u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if amount == -1 {
        amount = current_balance;
    }
    if amount <= 0 {
        return Err("Сумма должна быть положительной.".into());
    }
    if current_balance < amount {
        return Err("Недостаточно средств на балансе.".into());
    }

    let current_deposit = u_data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
    let current_banker = u_data
        .get("bank_name")
        .and_then(|v| v.as_i64().map(|n| n.to_string()).or_else(|| v.as_str().map(ToString::to_string)));
    if let Some(cb) = current_banker {
        if !cb.is_empty() && cb != target_banker_id.to_string() && current_deposit > 0 {
            return Err("У вас уже есть активный вклад в другом банке! Сначала снимите все средства.".into());
        }
    }

    let total_dep = current_deposit
        .checked_add(amount)
        .ok_or_else(|| "Переполнение суммы вклада.".to_string())?;
    let old_cap = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    let new_cap = old_cap
        .checked_add(amount)
        .ok_or_else(|| "Переполнение капитала банка.".to_string())?;

    u_data["balance"] = json!(current_balance - amount);
    u_data["bank_deposit"] = json!(total_dep);
    u_data["bank_name"] = json!(target_banker_id);
    u_data["deposit_start_time"] = json!(now_secs() as i64);

    state.user_mgr.set_in_cache(eff_cid, user_id, u_data).await;
    state.user_mgr.mark_dirty(eff_cid, user_id);
    drop(_guard);
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

    let mut b_upd = Map::new();
    b_upd.insert("capital".into(), json!(new_cap));
    create_or_update_bank(state, eff_cid, target_banker_id, b_upd).await;

    Ok((amount, total_dep))
}

async fn process_withdraw_in_memory(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    current_banker_id: i64,
    mut amount: i64,
) -> Result<i64, String> {
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let bank_lock = state.get_bank_lock(eff_cid, current_banker_id);
    let _bank_guard = bank_lock.lock().await;

    let bank_data = get_bank_info(state, eff_cid, &current_banker_id.to_string()).await;
    let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
    let _guard = lock.lock().await;

    let mut u_data = state
        .user_mgr
        .get_user_data_locked(eff_cid, user_id, None, None)
        .await
        .map_err(|_| "Ошибка чтения данных пользователя.".to_string())?;
    let mut current_deposit = u_data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
    let current_balance = u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let mut bank_capital = bank_data
        .as_ref()
        .and_then(|b| b.get("capital").and_then(|v| v.as_i64()))
        .unwrap_or(0);

    let deposit_start_time = u_data
        .get("deposit_start_time")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if deposit_start_time > 1_700_000_000 && current_deposit > 0 {
        let now = now_secs() as i64;
        let days_held = ((now - deposit_start_time) / 86400).clamp(0, 30);
        if days_held > 0 {
            let rate = bank_data
                .as_ref()
                .and_then(|b| b.get("deposit_rate").and_then(|v| v.as_f64()))
                .unwrap_or(DEFAULT_DEPOSIT_RATE);
            let loyalty = ((days_held as f64) * 0.5).min(5.0);
            let final_rate = rate + loyalty;
            let mut interest = (current_deposit as f64 * (final_rate / 100.0) * days_held as f64) as i64;
            if bank_data.is_some() {
                interest = interest.min(bank_capital.max(0));
            }
            if interest > 0 {
                current_deposit = current_deposit.saturating_add(interest);
                if bank_data.is_some() {
                    bank_capital = (bank_capital - interest).max(0);
                }
            }
        }
    }

    if amount == -1 {
        amount = current_deposit;
    }
    if amount <= 0 {
        return Err("Сумма должна быть положительной.".into());
    }
    if current_deposit < amount {
        return Err(format!("На вашем вкладе только {current_deposit} сыроежек."));
    }

    let new_balance = current_balance
        .checked_add(amount)
        .ok_or_else(|| "Переполнение баланса при снятии.".to_string())?;

    if bank_data.is_some() {
        if bank_capital < amount {
            return Err("У банка недостаточно ликвидности (капитала), чтобы выдать вам деньги сейчас.".into());
        }
        bank_capital -= amount;
        let mut b_upd = Map::new();
        b_upd.insert("capital".into(), json!(bank_capital));
        create_or_update_bank(state, eff_cid, current_banker_id, b_upd).await;
    }

    let rem_dep = current_deposit - amount;
    u_data["balance"] = json!(new_balance);
    u_data["bank_deposit"] = json!(rem_dep);
    if rem_dep <= 0 {
        u_data["bank_name"] = Value::Null;
        u_data["deposit_start_time"] = json!(0);
    } else {
        u_data["deposit_start_time"] = json!(now_secs() as i64);
    }

    state.user_mgr.set_in_cache(eff_cid, user_id, u_data).await;
    state.user_mgr.mark_dirty(eff_cid, user_id);
    drop(_guard);
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

    Ok(amount)
}

// ───────────────────────── /bank ─────────────────────────
pub async fn cmd_bank(state: &Arc<AppState>, bot: &Arc<BotClient>, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let reply_cid = message.chat.id;
    let user_id = user.id;
    let chat_id = state.user_mgr.resolve_chat_id(reply_cid, user_id);

    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if args.is_empty() {
        let bank_title = get_season_string(&state.db, &state.cache, "bank_title", "🏦 Банки Сыроежек").await;
        let _ = bot
            .send_html(
                reply_cid,
                format!(
                    "{bank_title}\n\n\
                     Вы можете вложить свои деньги в банк под процент.\n\
                     Команды:\n\
                     <code>/bank info [Название или ID]</code> - Информация о банке\n\
                     <code>/bank list</code> - Список всех банков в чате\n\
                     <code>/bank deposit [сумма] [Название или ID]</code>\n\
                     <code>/bank withdraw [сумма]</code> - Снять со своего вклада\n\
                     <code>/bank withdraw all</code> - Снять все деньги\n\n\
                     <i>(Вы можете иметь вклад только в одном банке одновременно.\n\
                     Каждый день хранения средств увеличивает ваш процент на +0.5%)</i>"
                ),
            )
            .await;
        return;
    }

    let action = args[0].to_lowercase();

    if action == "list" {
        let col = format!("chats/{chat_id}/banks");
        let docs = match state.db.list_collection(&col).await {
            Ok(d) => d,
            Err(e) => {
                let _ = bot
                    .send_html(reply_cid, format!("❌ Ошибка получения списка банков:\n<code>{}</code>", escape_html(&e.to_string())))
                    .await;
                return;
            }
        };
        if docs.is_empty() {
            let _ = bot.send_html(reply_cid, "🏦 В этом чате пока нет банков.").await;
            return;
        }
        let mut text = String::from("🏦 <b>Список Банков:</b>\n\n");
        for (doc_id, b_data) in docs {
            let rate = b_data.get("deposit_rate").and_then(|v| v.as_f64()).unwrap_or(DEFAULT_DEPOSIT_RATE);
            let name = escape_html(b_data.get("name").and_then(|v| v.as_str()).unwrap_or("Банк"));
            let capital = b_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
            text.push_str(&format!(
                "🏛 <b>{name}</b>\nID Банкира: <code>{doc_id}</code>\nСтавка по вкладу: <b>{rate}%</b> в день\nКапитал: <b>{capital}</b> сыр.\n\n"
            ));
        }
        let _ = bot.send_html(reply_cid, text).await;
        return;
    }

    if action == "info" {
        if args.len() < 2 {
            let _ = bot
                .send_html(reply_cid, "Укажите название банка или ID: <code>/bank info [Название]</code>")
                .await;
            return;
        }
        let identifier = args[1..].join(" ");
        let Some(bank_data) = get_bank_info(state, chat_id, &identifier).await else {
            let _ = bot.send_html(reply_cid, "🏦 Банк не найден.").await;
            return;
        };
        let rate = bank_data.get("deposit_rate").and_then(|v| v.as_f64()).unwrap_or(DEFAULT_DEPOSIT_RATE);
        let bid = bank_data.get("banker_id").and_then(|v| v.as_i64());
        let name = escape_html(bank_data.get("name").and_then(|v| v.as_str()).unwrap_or("Банк"));
        let capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);

        if is_shabby_bank(Some(&bank_data), bid) {
            let durability = bank_data.get("durability").and_then(|v| v.as_i64()).unwrap_or(100);
            let fire_risk = bank_data.get("fire_risk").and_then(|v| v.as_i64()).unwrap_or(15);
            let babki = bank_data.get("babki_queue").and_then(|v| v.as_i64()).unwrap_or(20);
            let border_heat = bank_data.get("border_heat").and_then(|v| v.as_i64()).unwrap_or(15);
            let oil_barrels = bank_data.get("oil_barrels").and_then(|v| v.as_i64()).unwrap_or(1000);
            let banker_name = escape_html(bank_data.get("banker_name").and_then(|v| v.as_str()).unwrap_or("🦖"));
            let bid_str = bid.map(|n| n.to_string()).unwrap_or_else(|| "?".into());

            let caption = format!(
                "🏛 <b>{name}</b> <i>[Вадия • Aladeen Oil Tower]</i>\n\
                 <i>«Всё максимально Аладин: сыроежки качают нефть прямо из пустыни Вадии»</i>\n\n\
                 👑 Владелец: <code>{banker_name}</code> (ID: <code>{bid_str}</code>)\n\
                 📈 Ставка по вкладу: <b>{rate}%</b> в день | 🛢 Нефти: <b>{}</b> барр.\n\
                 💰 Капитал банка: <b>{}</b> сыр.\n\n\
                 🏙 <i>Состояние высотки в Вадии:</i>\n\
                 🏢 Фасад высотки: <b>{durability}%</b>\n\
                 🔥 Центрифуга: <b>{fire_risk}%</b>\n\
                 👸 Очередь шейхов: <b>{babki}%</b>\n\
                 🕵️ Санкции ООН: <b>{border_heat}%</b>",
                format_spaces(oil_barrels),
                format_spaces(capital),
            );
            if let Some(photo) = load_shabby_bank_image(&state.config.assets_root) {
                if bot
                    .send_photo(reply_cid, "shabby_bank.jpg", photo, Some(&caption), None)
                    .await
                    .is_ok()
                {
                    return;
                }
            }
            let _ = bot.send_html(reply_cid, caption).await;
            return;
        }

        let bid_str = bid.map(|n| n.to_string()).unwrap_or_else(|| "?".into());
        let _ = bot
            .send_html(
                reply_cid,
                format!(
                    "🏛 <b>{name}</b>\n\nВладелец (ID): <code>{bid_str}</code>\nСтавка по вкладу: <b>{rate}%</b> в день\nКапитал банка: <b>{capital}</b> сыр.\n"
                ),
            )
            .await;
        return;
    }

    if matches!(
        action.as_str(),
        "upgrade" | "upgrades" | "улучшить" | "улучшения" | "stat" | "stats" | "стат" | "статистика"
    ) {
        cmd_bank_stats(state, bot, message).await;
        return;
    }

    if !matches!(action.as_str(), "deposit" | "withdraw") {
        let _ = bot
            .send_html(reply_cid, "Неизвестное действие. Используйте /bank без аргументов для справки.")
            .await;
        return;
    }

    if args.len() < 2 {
        let _ = bot.send_html(reply_cid, "Укажите сумму или 'all'.").await;
        return;
    }

    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    let mut current_deposit = data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
    let current_banker_id = data.get("bank_name").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
    });

    if action == "withdraw" && current_banker_id.is_none() {
        let last_daily = data.get("last_daily_time").and_then(|v| v.as_i64()).unwrap_or(0);
        let dep_start = data.get("deposit_start_time").and_then(|v| v.as_i64()).unwrap_or(0);
        let start_time = if last_daily > 0 { last_daily } else { dep_start };
        if start_time > 1_700_000_000 && current_deposit > 0 {
            let days_held = (((now_secs() as i64) - start_time) / 86400).clamp(0, 30);
            if days_held > 0 {
                let mut temp = current_deposit;
                for _ in 0..days_held {
                    let rate = if temp <= 100_000_000 {
                        0.01
                    } else if temp <= 1_000_000_000 {
                        0.005
                    } else {
                        0.002
                    };
                    temp = temp.saturating_add((temp as f64 * rate) as i64);
                }
                current_deposit = temp;
            }
        }
    }

    let amount_str = args[1];
    let is_all = is_all_kw(amount_str);
    let amount = if is_all {
        if action == "withdraw" {
            current_deposit
        } else {
            data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0)
        }
    } else {
        match amount_str.parse::<i64>() {
            Ok(n) => n,
            Err(_) => {
                let _ = bot.send_html(reply_cid, "Сумма должна быть числом или 'all'.").await;
                return;
            }
        }
    };

    if amount <= 0 {
        let _ = bot.send_html(reply_cid, "Недостаточно средств для этой операции.").await;
        return;
    }

    if action == "deposit" {
        let bank_data = if args.len() < 3 {
            match current_banker_id {
                Some(cb) => get_bank_info(state, chat_id, &cb.to_string()).await,
                None => None,
            }
        } else {
            let identifier = args[2..].join(" ");
            get_bank_info(state, chat_id, &identifier).await
        };

        let Some(b_data) = bank_data else {
            if args.len() < 3 {
                let usage = if is_all { "deposit all [Название]" } else { "deposit [сумма] [Название]" };
                let _ = bot
                    .send_html(reply_cid, format!("Укажите название банка или ID: <code>/bank {usage}</code>"))
                    .await;
            } else {
                let _ = bot.send_html(reply_cid, "🏦 Банк не найден.").await;
            }
            return;
        };

        let Some(target_banker_id) = b_data.get("banker_id").and_then(|v| v.as_i64()) else {
            let _ = bot.send_html(reply_cid, "🏦 Банк не найден.").await;
            return;
        };
        let tx_amount = if is_all { -1 } else { amount };
        match process_deposit_in_memory(state, chat_id, user_id, target_banker_id, tx_amount).await {
            Ok((actual_amount, total_dep)) => {
                invalidate_bank_cache(
                    state,
                    chat_id,
                    Some(target_banker_id),
                    b_data.get("name").and_then(|v| v.as_str()),
                );
                let b_name = escape_html(b_data.get("name").and_then(|v| v.as_str()).unwrap_or("Банк"));
                let _ = bot
                    .send_html(
                        reply_cid,
                        format!(
                            "✅ Депозит пополнен на {actual_amount} сыр. в банке <b>{b_name}</b>.\nВаш общий вклад: {total_dep}."
                        ),
                    )
                    .await;
            }
            Err(e) => {
                let _ = bot.send_html(reply_cid, format!("❌ {e}")).await;
            }
        }
        return;
    }

    // Withdraw
    let tx_amount = if is_all { -1 } else { amount };
    let Some(cb_id) = current_banker_id else {
        let lock = state.user_mgr.get_user_lock(chat_id, user_id);
        let _guard = lock.lock().await;
        let Ok(mut u_data) = state.user_mgr.get_user_data_locked(chat_id, user_id, None, None).await else {
            return;
        };
        let locked_bank_id = u_data.get("bank_name").and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        });
        if let Some(actual_cb) = locked_bank_id {
            drop(_guard);
            match process_withdraw_in_memory(state, chat_id, user_id, actual_cb, tx_amount).await {
                Ok(actual) => {
                    invalidate_bank_cache(state, chat_id, Some(actual_cb), None);
                    let _ = bot
                        .send_html(reply_cid, format!("💸 Снято {actual} сыроежек со счета."))
                        .await;
                }
                Err(e) => {
                    let _ = bot.send_html(reply_cid, format!("❌ {e}")).await;
                }
            }
            return;
        }

        let mut locked_dep = u_data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
        if locked_dep <= 0 {
            let _ = bot.send_html(reply_cid, "У вас нет средств на банковском счете.").await;
            return;
        }
        let last_daily = u_data.get("last_daily_time").and_then(|v| v.as_i64()).unwrap_or(0);
        let dep_start = u_data.get("deposit_start_time").and_then(|v| v.as_i64()).unwrap_or(0);
        let start_time = if last_daily > 0 { last_daily } else { dep_start };
        if start_time > 1_700_000_000 {
            let days_held = (((now_secs() as i64) - start_time) / 86400).clamp(0, 30);
            if days_held > 0 {
                let mut temp = locked_dep;
                for _ in 0..days_held {
                    let rate = if temp <= 100_000_000 {
                        0.01
                    } else if temp <= 1_000_000_000 {
                        0.005
                    } else {
                        0.002
                    };
                    temp = temp.saturating_add((temp as f64 * rate) as i64);
                }
                locked_dep = temp;
            }
        }
        let actual_withdraw = if is_all { locked_dep } else { amount.min(locked_dep) };
        if actual_withdraw <= 0 {
            let _ = bot.send_html(reply_cid, "У вас нет средств на банковском счете.").await;
            return;
        }
        let cur_bal = u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        let Some(new_bal) = cur_bal.checked_add(actual_withdraw) else {
            let _ = bot.send_html(reply_cid, "❌ Переполнение баланса при снятии.").await;
            return;
        };
        let rem = locked_dep - actual_withdraw;
        u_data["bank_deposit"] = json!(rem);
        u_data["balance"] = json!(new_bal);
        if rem <= 0 {
            u_data["deposit_start_time"] = json!(0);
        } else {
            let now = now_secs() as i64;
            u_data["deposit_start_time"] = json!(now);
            if last_daily > 0 {
                u_data["last_daily_time"] = json!(now);
            }
        }
        state.user_mgr.set_in_cache(chat_id, user_id, u_data).await;
        state.user_mgr.mark_dirty(chat_id, user_id);
        drop(_guard);
        let _ = state.user_mgr.flush_user_cache_immediately(chat_id, user_id).await;
        let _ = bot
            .send_html(reply_cid, format!("💸 Снято {actual_withdraw} сыроежек со старого системного счета."))
            .await;
        return;
    };

    match process_withdraw_in_memory(state, chat_id, user_id, cb_id, tx_amount).await {
        Ok(actual) => {
            invalidate_bank_cache(state, chat_id, Some(cb_id), None);
            let _ = bot
                .send_html(reply_cid, format!("💸 Снято {actual} сыроежек со счета."))
                .await;
        }
        Err(e) => {
            let _ = bot.send_html(reply_cid, format!("❌ {e}")).await;
        }
    }
}

// ───────────────────────── создать банк / bankrate / offshore ─────────────────────────
pub async fn cmd_create_bank(state: &AppState, bot: &BotClient, message: &Message, raw_name: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;

    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    if !data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot
            .send_html(chat_id, "❌ Только официально назначенные Банкиры могут создавать банки.")
            .await;
        return;
    }

    let name_trimmed: String = raw_name.trim().chars().take(60).collect();
    if name_trimmed.is_empty() {
        let _ = bot
            .send_html(chat_id, "Использование: <code>создать банк [Название]</code>")
            .await;
        return;
    }

    if let Some(existing) = get_bank_info(state, chat_id, &user_id.to_string()).await {
        let existing_name = escape_html(existing.get("name").and_then(|v| v.as_str()).unwrap_or("Банк"));
        let _ = bot
            .send_html(chat_id, format!("❌ У вас уже есть банк: <b>{existing_name}</b>"))
            .await;
        return;
    }

    let mut m = Map::new();
    m.insert("name".into(), json!(name_trimmed));
    m.insert("capital".into(), json!(0));
    m.insert("banker_name".into(), json!(user.full_name()));
    m.insert("deposit_rate".into(), json!(DEFAULT_DEPOSIT_RATE));
    create_or_update_bank(state, chat_id, user_id, m).await;

    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🏛 <b>Банк успешно создан!</b>\nНазвание: {}\nТеперь игроки могут вкладывать деньги в ваш банк:\n<code>/bank deposit [сумма] {user_id}</code>",
                escape_html(&name_trimmed)
            ),
        )
        .await;
}

pub async fn cmd_bank_rate(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;

    let Some(arg) = raw_args.split_whitespace().next() else {
        let _ = bot
            .send_html(
                chat_id,
                format!("Использование: <code>/bankrate [процент {}-{}]</code>", MIN_DEPOSIT_RATE as i64, MAX_DEPOSIT_RATE as i64),
            )
            .await;
        return;
    };

    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    if !data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot.send_html(chat_id, "❌ Вы не банкир.").await;
        return;
    }

    let Ok(rate) = arg.replace(',', ".").parse::<f64>() else {
        let _ = bot.send_html(chat_id, "Процент должен быть числом.").await;
        return;
    };
    if !(MIN_DEPOSIT_RATE..=MAX_DEPOSIT_RATE).contains(&rate) {
        let _ = bot
            .send_html(chat_id, format!("Процент должен быть от {MIN_DEPOSIT_RATE} до {MAX_DEPOSIT_RATE}."))
            .await;
        return;
    }

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let Some(bank_data) = get_bank_info(state, eff_cid, &user_id.to_string()).await else {
        let _ = bot.send_html(chat_id, "❌ У вас нет открытого банка.").await;
        return;
    };
    let actual_banker_id = bank_data.get("banker_id").and_then(|v| v.as_i64()).unwrap_or(user_id);
    let bank_lock = state.get_bank_lock(eff_cid, actual_banker_id);
    {
        let _bg = bank_lock.lock().await;
        let mut m = Map::new();
        m.insert("deposit_rate".into(), json!(rate));
        create_or_update_bank(state, eff_cid, actual_banker_id, m).await;
    }
    let _ = bot
        .send_html(chat_id, format!("📈 Процент по вкладам в вашем банке установлен на <b>{rate}%</b> в день."))
        .await;
}

pub async fn cmd_bank_offshore(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;

    let lock = state.user_mgr.get_user_lock(chat_id, user_id);
    let _guard = lock.lock().await;
    let Ok(mut data) = state.user_mgr.get_user_data_locked(chat_id, user_id, None, None).await else {
        return;
    };

    if data.get("is_offshore").and_then(|v| v.as_bool()).unwrap_or(false) {
        data["is_offshore"] = json!(false);
        state.user_mgr.set_in_cache(chat_id, user_id, data).await;
        state.user_mgr.mark_dirty(chat_id, user_id);
        drop(_guard);
        let _ = state.user_mgr.flush_user_cache_immediately(chat_id, user_id).await;
        let _ = bot
            .send_html(chat_id, "🏝 Вы отключили оффшорный статус. Ваш банковский счет снова виден всем.")
            .await;
        return;
    }

    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if balance < OFFSHORE_PRICE {
        let _ = bot
            .send_html(chat_id, format!("❌ Оформление оффшорного счета стоит {OFFSHORE_PRICE} сыроежек. У вас недостаточно средств."))
            .await;
        return;
    }

    data["balance"] = json!(balance - OFFSHORE_PRICE);
    data["is_offshore"] = json!(true);
    state.user_mgr.set_in_cache(chat_id, user_id, data).await;
    state.user_mgr.mark_dirty(chat_id, user_id);
    drop(_guard);
    let _ = state.user_mgr.flush_user_cache_immediately(chat_id, user_id).await;

    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🏝 <b>Оффшорный счет активирован!</b>\n\
                 Списано {OFFSHORE_PRICE} сыр. Теперь ваш вклад скрыт от других игроков в /profile.\n\
                 <i>(Банк будет снимать 0.5% от вашего депозита при начислении процентов за обслуживание)</i>"
            ),
        )
        .await;
}

// ───────────────────────── BANK STATS & PANEL ─────────────────────────
fn bank_stats_kb(banker_id: i64) -> InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button("📊 Главная", format!("bstat_main_{banker_id}"))
        .button("👥 Вкладчики", format!("bstat_deps_{banker_id}"))
        .button("🤝 Должники", format!("bstat_loans_{banker_id}"))
        .button("⚙️ Настройки", format!("bstat_settings_{banker_id}"))
        .button("⬆️ Улучшения", format!("bstat_upgrades_{banker_id}"))
        .button("💼 Схемы", format!("bstat_schemes_{banker_id}"))
        .adjust(2)
        .as_markup()
}

async fn cached_bank_users_snapshot(state: &AppState, chat_id: i64) -> Vec<(String, Value)> {
    let cache_key = format!("bank_chat_users_{chat_id}");
    if let Some(cached) = state.cache.get(&cache_key) {
        if let Some(arr) = cached.as_array() {
            return arr
                .iter()
                .filter_map(|item| {
                    let uid = item.get("uid")?.as_str()?.to_string();
                    let val = item.get("u")?.clone();
                    Some((uid, val))
                })
                .collect();
        }
    }
    let docs = state
        .db
        .list_collection(&format!("chats/{chat_id}/users"))
        .await
        .unwrap_or_default();
    if !docs.is_empty() {
        let arr: Vec<Value> = docs
            .iter()
            .map(|(uid, u)| json!({ "uid": uid, "u": u }))
            .collect();
        state
            .cache
            .set(cache_key, Value::Array(arr), Some(120.0));
    }
    docs
}

async fn generate_bank_main_stats(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    bank_data: &mut Value,
) -> String {
    let actual_banker_id = bank_data.get("banker_id").and_then(|v| v.as_i64()).unwrap_or(user_id);
    let current_time = now_secs() as i64;
    let audit_risk = bank_data.get("audit_risk_until").and_then(|v| v.as_i64()).unwrap_or(0);
    let mut audit_warning = String::new();
    if current_time < audit_risk {
        audit_warning = "\n⚠️ <b>ВНИМАНИЕ: ЦБ ведет проверку ваших счетов!</b>".to_string();
        let caught = { rand::thread_rng().gen::<f64>() < FORGE_AUDIT_FINE_CHANCE };
        if caught {
            let cap = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
            let new_capital = (cap - FORGE_AUDIT_FINE).max(0);
            let mut m = Map::new();
            m.insert("capital".into(), json!(new_capital));
            m.insert("audit_risk_until".into(), json!(0));
            create_or_update_bank(state, chat_id, actual_banker_id, m).await;
            bank_data["capital"] = json!(new_capital);
            bank_data["audit_risk_until"] = json!(0);
            audit_warning = format!(
                "\n🚨 <b>АУДИТ ПРОВАЛЕН!</b> ЦБ обнаружил нарушения и выписал штраф <b>{FORGE_AUDIT_FINE}</b> сыр.!"
            );
        }
    }

    let users_docs = cached_bank_users_snapshot(state, chat_id).await;
    let mut total_deposits = 0_i64;
    let mut total_depositors = 0_i64;
    let mut total_loans_given = 0_i64;
    let mut overdue_loans = 0_i64;
    let bank_debt_prefix = format!("bank_{actual_banker_id}_");

    for (_, u) in &users_docs {
        let bn = u.get("bank_name").and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
        });
        if bn == Some(actual_banker_id) {
            total_deposits += u.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
            total_depositors += 1;
        }
        if let Some(debts) = u.get("debts").and_then(|v| v.as_object()) {
            for (k, v) in debts {
                let amt = v.as_i64().unwrap_or(0);
                if amt <= 0 || !k.starts_with(&bank_debt_prefix) {
                    continue;
                }
                total_loans_given += amt;
                let parts: Vec<&str> = k.split('_').collect();
                if let Some(due) = parts.get(2).and_then(|s| s.parse::<i64>().ok()) {
                    if current_time > due {
                        overdue_loans += amt;
                    }
                }
            }
        }
    }

    if is_shabby_bank(Some(bank_data), Some(actual_banker_id)) {
        let (updates, incident_text) = check_and_apply_shabby_decay(bank_data);
        if !updates.is_empty() {
            let relocated = updates
                .get("wadiya_relocated")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let rel_paid = updates
                .get("wadiya_relocation_paid")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if let Some(obj) = bank_data.as_object_mut() {
                for (k, v) in &updates {
                    obj.insert(k.clone(), v.clone());
                }
            }
            create_or_update_bank(state, chat_id, actual_banker_id, updates).await;
            if relocated && chat_id < 0 {
                let ann = format_wadiya_relocation_announcement(bank_data, rel_paid);
                if let Some(photo) = load_shabby_bank_image(&state.config.assets_root) {
                    if state
                        .bot
                        .send_photo(chat_id, "shabby_bank.jpg", photo, Some(&ann), None)
                        .await
                        .is_err()
                    {
                        let _ = state.bot.send_html(chat_id, ann).await;
                    }
                } else {
                    let _ = state.bot.send_html(chat_id, ann).await;
                }
            }
        }
        return format_shabby_bank_stats(
            bank_data,
            total_depositors,
            total_deposits,
            total_loans_given,
            &audit_warning,
            incident_text.as_deref(),
        );
    }

    let rate = bank_data
        .get("deposit_rate")
        .and_then(|v| v.as_f64())
        .unwrap_or(DEFAULT_DEPOSIT_RATE);
    let capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    let name = escape_html(bank_data.get("name").and_then(|v| v.as_str()).unwrap_or("Банк"));
    format!(
        "📊 <b>Панель управления банком: {name}</b>\n\n\
         💰 <b>Ликвидность (Капитал):</b> {capital} сыр.\n\
         📈 <b>Ставка по вкладам:</b> {rate}%\n\n\
         👥 <b>Вкладчиков:</b> {total_depositors}\n\
         🏦 <b>Сумма на вкладах:</b> {total_deposits} сыр.\n\n\
         🤝 <b>Раздано кредитов:</b> {total_loans_given} сыр.\n\
         🚨 <b>Просроченных долгов:</b> {overdue_loans} сыр.\n{audit_warning}"
    )
}

pub async fn cmd_bank_stats(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let user_id = user.id;
    let chat_id = state.user_mgr.resolve_chat_id(message.chat.id, user_id);

    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    if !data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot.send_html(chat_id, "❌ Эта команда доступна только банкирам.").await;
        return;
    }

    let sick = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data)).await;
    if sick.iter().any(|d| d == "hepatitis") {
        let _ = bot
            .send_html(chat_id, "🦠 <b>Гепатит</b>: У вас нет сил на инкассацию, вам нужен покой.")
            .await;
        return;
    }

    let Some(mut bank_data) = get_bank_info(state, chat_id, &user_id.to_string()).await else {
        let _ = bot.send_html(chat_id, "❌ У вас нет открытого банка.").await;
        return;
    };

    let text = generate_bank_main_stats(state, chat_id, user_id, &mut bank_data).await;
    let actual_banker_id = bank_data.get("banker_id").and_then(|v| v.as_i64()).unwrap_or(user_id);
    let is_shabby = is_shabby_bank(Some(&bank_data), Some(user_id));
    let kb = if is_shabby {
        get_shabby_bank_kb(actual_banker_id, &bank_data)
    } else {
        bank_stats_kb(actual_banker_id)
    };

    if is_shabby {
        if let Some(photo) = load_shabby_bank_image(&state.config.assets_root) {
            if text.chars().count() <= 1024 {
                if bot
                    .send_photo(message.chat.id, "shabby_bank.jpg", photo, Some(&text), Some(&kb))
                    .await
                    .is_ok()
                {
                    return;
                }
            } else {
                let _ = bot
                    .send_photo(message.chat.id, "shabby_bank.jpg", photo, None, None)
                    .await;
            }
        }
    }

    let _ = bot
        .send_message(SendMessageParams::new(message.chat.id, text).markup(Some(kb)))
        .await;
}

pub async fn cmd_bank_guide(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let user_id = user.id;
    let chat_id = state.user_mgr.resolve_chat_id(message.chat.id, user_id);
    let actual_banker_id = get_bank_info(state, chat_id, &user_id.to_string())
        .await
        .and_then(|b| b.get("banker_id").and_then(|v| v.as_i64()))
        .unwrap_or(user_id);
    let _ = bot
        .send_message(
            SendMessageParams::new(message.chat.id, get_shabby_guide_text())
                .markup(Some(get_shabby_guide_kb(actual_banker_id))),
        )
        .await;
}

pub async fn cmd_pay_rent(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let user_id = user.id;
    let chat_id = state.user_mgr.resolve_chat_id(message.chat.id, user_id);
    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    let mut bank_data = get_bank_info(state, chat_id, &user_id.to_string()).await;
    if bank_data.is_none() {
        if let Some(co_of) = data.get("co_banker_of").and_then(|v| v.as_i64()) {
            bank_data = get_bank_info(state, chat_id, &co_of.to_string()).await;
        }
    }
    let is_banker = data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false);
    let has_co = data.get("co_banker_of").and_then(|v| v.as_i64()).is_some();
    let Some(bank) = bank_data else {
        let _ = bot.send_html(message.chat.id, "❌ Эта команда доступна только банкирам.").await;
        return;
    };
    if !is_banker && !has_co {
        let _ = bot.send_html(message.chat.id, "❌ Эта команда доступна только банкирам.").await;
        return;
    }
    let actual_banker_id = bank.get("banker_id").and_then(|v| v.as_i64()).unwrap_or(user_id);
    if !is_shabby_bank(Some(&bank), Some(user_id)) {
        let _ = bot
            .send_html(message.chat.id, "ℹ️ Ваш банк не требует оплаты суточной аренды земли.")
            .await;
        return;
    }
    let (_ok, msg, updates) =
        execute_shabby_repair(&state.db, &state.user_mgr, chat_id, actual_banker_id, "rent", &bank)
            .await;
    if !updates.is_empty() {
        create_or_update_bank(state, chat_id, actual_banker_id, updates).await;
    }
    let _ = bot.send_html(message.chat.id, msg).await;
}

async fn safe_edit_bank_msg(
    bot: &BotClient,
    msg: &Message,
    text: String,
    markup: InlineKeyboardMarkup,
) {
    if msg.photo.is_some() {
        let cap = if text.chars().count() <= 1024 {
            text
        } else {
            let mut s: String = text.chars().take(1020).collect();
            s.push('…');
            s
        };
        let _ = bot
            .edit_message_caption(
                EditMessageCaptionParams::new(msg.chat.id, msg.message_id, cap).markup(Some(markup)),
            )
            .await;
    } else {
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(msg.chat.id, msg.message_id, text).markup(Some(markup)),
            )
            .await;
    }
}

pub async fn cb_shabby_bank(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    if parts.len() < 3 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let action = parts[1];
    let Ok(banker_id) = parts[2].parse::<i64>() else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Ошибка данных."), true)
            .await;
        return;
    };
    let Some(msg) = &cb.message else { return };
    let chat_id = state.user_mgr.resolve_chat_id(msg.chat.id, banker_id);
    let bank_lock = state.get_bank_lock(chat_id, banker_id);
    let _bank_guard = bank_lock.lock().await;

    let Some(mut bank_data) = get_bank_info(state, chat_id, &banker_id.to_string()).await else {
        drop(_bank_guard);
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Банк не найден."), true)
            .await;
        return;
    };
    if !is_user_bank_owner(&bank_data, banker_id, cb.from.id) {
        drop(_bank_guard);
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Это не ваш банк!"), true)
            .await;
        return;
    }

    if action == "guide" {
        drop(_bank_guard);
        safe_edit_bank_msg(
            bot,
            msg,
            get_shabby_guide_text().to_string(),
            get_shabby_guide_kb(banker_id),
        )
        .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    let (_ok, alert_msg, updates) =
        execute_shabby_repair(&state.db, &state.user_mgr, chat_id, banker_id, action, &bank_data)
            .await;
    if !updates.is_empty() {
        if let Some(obj) = bank_data.as_object_mut() {
            for (k, v) in &updates {
                obj.insert(k.clone(), v.clone());
            }
        }
        create_or_update_bank(state, chat_id, banker_id, updates).await;
    }
    drop(_bank_guard);

    let clean: String = alert_msg
        .replace("<b>", "")
        .replace("</b>", "")
        .replace("<i>", "")
        .replace("</i>", "")
        .chars()
        .take(190)
        .collect();
    let _ = bot.answer_callback_query(&cb.id, Some(&clean), true).await;

    let text = generate_bank_main_stats(state, chat_id, banker_id, &mut bank_data).await;
    let kb = get_shabby_bank_kb(banker_id, &bank_data);
    safe_edit_bank_msg(bot, msg, text, kb).await;
}

pub async fn cb_bank_stats(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    if parts.len() < 3 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let action = parts[1];
    let (sub_type, banker_id) = if matches!(action, "buyupg" | "doinv" | "actlobby") {
        if parts.len() < 4 {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        }
        let Ok(bid) = parts[3].parse::<i64>() else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Некорректные данные."), true)
                .await;
            return;
        };
        (Some(parts[2]), bid)
    } else {
        let Ok(bid) = parts[2].parse::<i64>() else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Некорректные данные."), true)
                .await;
            return;
        };
        (None, bid)
    };

    let Some(msg) = &cb.message else { return };
    let chat_id = state.user_mgr.resolve_chat_id(msg.chat.id, banker_id);
    let Some(mut bank_data) = get_bank_info(state, chat_id, &banker_id.to_string()).await else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Банк не найден."), true)
            .await;
        return;
    };
    if !is_user_bank_owner(&bank_data, banker_id, cb.from.id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Это не ваш банк!"), true)
            .await;
        return;
    }

    let kb_for_panel = |bd: &Value| {
        if is_shabby_bank(Some(bd), Some(banker_id)) {
            get_shabby_bank_kb(banker_id, bd)
        } else {
            bank_stats_kb(banker_id)
        }
    };

    match action {
        "main" => {
            let text = generate_bank_main_stats(state, chat_id, banker_id, &mut bank_data).await;
            safe_edit_bank_msg(bot, msg, text, kb_for_panel(&bank_data)).await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "deps" => {
            let users = cached_bank_users_snapshot(state, chat_id).await;
            let mut depositors: Vec<(String, i64)> = users
                .into_iter()
                .filter_map(|(_, u)| {
                    let bn = u.get("bank_name").and_then(|v| {
                        v.as_i64()
                            .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
                    });
                    if bn == Some(banker_id) {
                        Some((
                            u.get("full_name").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string(),
                            u.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0),
                        ))
                    } else {
                        None
                    }
                })
                .collect();
            depositors.sort_by(|a, b| b.1.cmp(&a.1));

            let b_name = escape_html(bank_data.get("name").and_then(|v| v.as_str()).unwrap_or("Банк"));
            let mut text = format!("👥 <b>Топ вкладчиков банка {b_name}</b>\n\n");
            if depositors.is_empty() {
                text.push_str("<i>Вкладов пока нет.</i>");
            } else {
                for (i, (name, dep)) in depositors.into_iter().take(10).enumerate() {
                    text.push_str(&format!("{}. <b>{}</b>: {dep} сыр.\n", i + 1, escape_html(&name)));
                }
            }
            safe_edit_bank_msg(bot, msg, text, kb_for_panel(&bank_data)).await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "loans" => {
            let users = cached_bank_users_snapshot(state, chat_id).await;
            let prefix = format!("bank_{banker_id}_");
            let mut debtors: Vec<(String, i64)> = users
                .into_iter()
                .filter_map(|(_, u)| {
                    let total_debt: i64 = u
                        .get("debts")
                        .and_then(|v| v.as_object())
                        .map(|m| {
                            m.iter()
                                .filter(|(k, _)| k.starts_with(&prefix))
                                .map(|(_, v)| v.as_i64().unwrap_or(0).max(0))
                                .sum()
                        })
                        .unwrap_or(0);
                    if total_debt > 0 {
                        Some((
                            u.get("full_name").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string(),
                            total_debt,
                        ))
                    } else {
                        None
                    }
                })
                .collect();
            debtors.sort_by(|a, b| b.1.cmp(&a.1));

            let b_name = escape_html(bank_data.get("name").and_then(|v| v.as_str()).unwrap_or("Банк"));
            let mut text = format!("🤝 <b>Топ должников банка {b_name}</b>\n\n");
            if debtors.is_empty() {
                text.push_str("<i>Должников пока нет.</i>");
            } else {
                for (i, (name, debt)) in debtors.into_iter().take(10).enumerate() {
                    text.push_str(&format!("{}. <b>{}</b>: {debt} сыр.\n", i + 1, escape_html(&name)));
                }
            }
            safe_edit_bank_msg(bot, msg, text, kb_for_panel(&bank_data)).await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "settings" => {
            let rate = bank_data.get("deposit_rate").and_then(|v| v.as_f64()).unwrap_or(DEFAULT_DEPOSIT_RATE);
            let b_name = escape_html(bank_data.get("name").and_then(|v| v.as_str()).unwrap_or("Банк"));
            let text = format!(
                "⚙️ <b>Настройки банка {b_name}</b>\n\n\
                 Текущая ставка: <b>{rate}%</b>\n\n\
                 📌 <i>Команды:</i>\n\
                 <code>/bankrate [{}-{}]</code> - Изменить ставку по вкладам.\n\
                 <code>/bank_offshore</code> - Скрыть свои средства в оффшоре.\n\
                 <code>/incass</code> - Запустить рейс инкассаторов.\n\
                 Выдавать кредиты можно реплаем: <code>кредит [сумма] [%] [срок]</code>",
                MIN_DEPOSIT_RATE as i64,
                MAX_DEPOSIT_RATE as i64
            );
            safe_edit_bank_msg(bot, msg, text, kb_for_panel(&bank_data)).await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "schemes" => {
            show_bank_schemes(bot, msg, &bank_data, banker_id).await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "invmenu" => {
            show_investment_menu(bot, msg, banker_id).await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "doinv" => {
            let Some(cfg) = sub_type.and_then(invest_cfg) else {
                let _ = bot.answer_callback_query(&cb.id, Some("Неизвестная инвестиция."), true).await;
                return;
            };
            let bank_lock = state.get_bank_lock(chat_id, banker_id);
            let _bg = bank_lock.lock().await;
            let Some(mut bank_data) = get_bank_info(state, chat_id, &banker_id.to_string()).await else {
                drop(_bg);
                let _ = bot.answer_callback_query(&cb.id, Some("❌ Банк не найден."), true).await;
                return;
            };
            let current_time = now_secs() as i64;
            let last_invest = bank_data.get("last_invest_time").and_then(|v| v.as_i64()).unwrap_or(0);
            if current_time - last_invest < INVEST_COOLDOWN {
                drop(_bg);
                let mins_left = ((INVEST_COOLDOWN - (current_time - last_invest) + 59) / 60).max(1);
                let _ = bot
                    .answer_callback_query(
                        &cb.id,
                        Some(&format!("⏳ Отдел инвестиций на перерыве! Следующая сделка через {mins_left} мин.")),
                        true,
                    )
                    .await;
                return;
            }
            let capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
            if capital < INVEST_MIN_CAPITAL {
                drop(_bg);
                let _ = bot
                    .answer_callback_query(
                        &cb.id,
                        Some(&format!("❌ Нужно минимум {} капитала!", format_spaces(INVEST_MIN_CAPITAL))),
                        true,
                    )
                    .await;
                return;
            }
            let invest_amt = ((capital as f64 * INVEST_RATIO) as i64).min(INVEST_MAX_STAKE);
            let win = { rand::thread_rng().gen::<f64>() < cfg.0 };
            let mut m = Map::new();
            m.insert("last_invest_time".into(), json!(current_time));
            let answer_msg = if win {
                let profit = (invest_amt as f64 * cfg.1) as i64;
                let new_cap = capital.saturating_add(profit);
                m.insert("capital".into(), json!(new_cap));
                bank_data["capital"] = json!(new_cap);
                create_or_update_bank(state, chat_id, banker_id, m).await;
                format!("📈 {}: УСПЕХ!\nПрибыль: +{} сыр.", cfg.2, format_spaces(profit))
            } else {
                let loss = (invest_amt as f64 * INVEST_LOSS_RATIO) as i64;
                let new_cap = (capital - loss).max(0);
                m.insert("capital".into(), json!(new_cap));
                bank_data["capital"] = json!(new_cap);
                create_or_update_bank(state, chat_id, banker_id, m).await;
                format!("📉 {}: ПРОВАЛ!\nПотеряно: -{} сыр.", cfg.2, format_spaces(loss))
            };
            drop(_bg);
            let _ = bot.answer_callback_query(&cb.id, Some(&answer_msg), true).await;
            show_bank_schemes(bot, msg, &bank_data, banker_id).await;
        }
        "forge" => {
            let bank_lock = state.get_bank_lock(chat_id, banker_id);
            let _bg = bank_lock.lock().await;
            let Some(mut bank_data) = get_bank_info(state, chat_id, &banker_id.to_string()).await else {
                drop(_bg);
                let _ = bot.answer_callback_query(&cb.id, Some("❌ Банк не найден."), true).await;
                return;
            };
            let current_time = now_secs() as i64;
            let last_forge = bank_data.get("last_forge_time").and_then(|v| v.as_i64()).unwrap_or(0);
            if current_time - last_forge < FORGE_COOLDOWN {
                drop(_bg);
                let rem = (FORGE_COOLDOWN - (current_time - last_forge)) / 60;
                let _ = bot
                    .answer_callback_query(&cb.id, Some(&format!("⏳ Станок перегрет! Остынет через {rem} мин.")), true)
                    .await;
                return;
            }
            let new_capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0).saturating_add(FORGE_AMOUNT);
            let audit_time = current_time + FORGE_AUDIT_DURATION;
            let mut m = Map::new();
            m.insert("capital".into(), json!(new_capital));
            m.insert("last_forge_time".into(), json!(current_time));
            m.insert("audit_risk_until".into(), json!(audit_time));

            bank_data["capital"] = json!(new_capital);
            bank_data["last_forge_time"] = json!(current_time);
            bank_data["audit_risk_until"] = json!(audit_time);

            let answer_msg = if is_shabby_bank(Some(&bank_data), Some(banker_id)) {
                let fire = (bank_data.get("fire_risk").and_then(|v| v.as_i64()).unwrap_or(65) + 30).min(100);
                let anger = (bank_data.get("inspection_anger").and_then(|v| v.as_i64()).unwrap_or(50) + 20).min(100);
                m.insert("fire_risk".into(), json!(fire));
                m.insert("inspection_anger".into(), json!(anger));
                create_or_update_bank(state, chat_id, banker_id, m).await;
                format!(
                    "🖨 ДР-Р-Р... Золотой станок Аладина задымил в пентхаусе Вадии!\n+{} сыр. напечатано!\n🔥 Нагрузка центрифуги взлетела до {fire}%! Срочно охладите!",
                    format_spaces(FORGE_AMOUNT)
                )
            } else {
                create_or_update_bank(state, chat_id, banker_id, m).await;
                format!(
                    "🖨 Тр-р-р... Напечатано {FORGE_AMOUNT} сыр.!\n⚠️ ОСТОРОЖНО: Риск аудита ЦБ на 2 часа!"
                )
            };
            drop(_bg);
            let _ = bot.answer_callback_query(&cb.id, Some(&answer_msg), true).await;
            show_bank_schemes(bot, msg, &bank_data, banker_id).await;
        }
        "audit" => {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Чтобы провести аудит, используйте команду:\nаудит [ID/реплай]"), true)
                .await;
        }
        "lobbymenu" => {
            show_lobbying_menu(bot, msg, banker_id).await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "actlobby" => {
            let Some(cfg) = sub_type.and_then(lobby_cfg) else {
                let _ = bot.answer_callback_query(&cb.id, Some("Неизвестная программа."), true).await;
                return;
            };
            let bank_lock = state.get_bank_lock(chat_id, banker_id);
            let _bg = bank_lock.lock().await;
            let Some(bank_data) = get_bank_info(state, chat_id, &banker_id.to_string()).await else {
                drop(_bg);
                let _ = bot.answer_callback_query(&cb.id, Some("❌ Банк не найден."), true).await;
                return;
            };
            let capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
            if capital < cfg.0 {
                drop(_bg);
                let _ = bot
                    .answer_callback_query(
                        &cb.id,
                        Some(&format!("❌ Нужно {} капитала для {}!", cfg.0, cfg.2)),
                        true,
                    )
                    .await;
                return;
            }
            let current_time = now_secs() as i64;
            if current_time < bank_data.get("lobby_until").and_then(|v| v.as_i64()).unwrap_or(0) {
                drop(_bg);
                let _ = bot
                    .answer_callback_query(&cb.id, Some("⏳ Лобби уже активно!"), true)
                    .await;
                return;
            }
            let lobby_until = current_time + (cfg.1 * 3600);
            let sub = sub_type.unwrap_or("golden");
            let mut m = Map::new();
            m.insert("capital".into(), json!(capital - cfg.0));
            m.insert("lobby_until".into(), json!(lobby_until));
            m.insert("lobby_type".into(), json!(sub));
            create_or_update_bank(state, chat_id, banker_id, m).await;
            let b_name = escape_html(bank_data.get("name").and_then(|v| v.as_str()).unwrap_or("Банк"));
            drop(_bg);

            let ann = format!(
                "📢 <b>ЛОББИРОВАНИЕ!</b>\n\n\
                 Банк <b>{b_name}</b> пролоббировал программу <b>{}</b>!\n\
                 🚀 В ближайшие {} ч. в чате действуют особые условия!",
                cfg.2, cfg.1
            );
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(msg.chat.id, msg.message_id, &ann))
                .await;
            let _ = bot.send_html(msg.chat.id, ann).await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "upgrades" => {
            show_bank_upgrades(bot, msg, &bank_data, banker_id).await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "buyupg" => {
            let Some((field, base_price, name)) = sub_type.and_then(upgrade_cfg) else {
                let _ = bot.answer_callback_query(&cb.id, Some("Неизвестное улучшение."), true).await;
                return;
            };
            let bank_lock = state.get_bank_lock(chat_id, banker_id);
            let _bg = bank_lock.lock().await;
            let Some(mut bank_data) = get_bank_info(state, chat_id, &banker_id.to_string()).await else {
                drop(_bg);
                let _ = bot.answer_callback_query(&cb.id, Some("❌ Банк не найден."), true).await;
                return;
            };
            let lvl = bank_data.get(field).and_then(|v| v.as_i64()).unwrap_or(0);
            if lvl >= MAX_UPGRADE_LEVEL {
                drop(_bg);
                let _ = bot.answer_callback_query(&cb.id, Some("Максимальный уровень!"), true).await;
                return;
            }
            let price = base_price * (lvl + 1);
            let capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
            if capital < price {
                drop(_bg);
                let _ = bot.answer_callback_query(&cb.id, Some("❌ Недостаточно капитала банка!"), true).await;
                return;
            }
            let mut m = Map::new();
            m.insert("capital".into(), json!(capital - price));
            m.insert(field.into(), json!(lvl + 1));
            bank_data["capital"] = json!(capital - price);
            bank_data[field] = json!(lvl + 1);
            create_or_update_bank(state, chat_id, banker_id, m).await;
            drop(_bg);
            let _ = bot
                .answer_callback_query(&cb.id, Some(&format!("✅ {name}: уровень {}!", lvl + 1)), false)
                .await;
            show_bank_upgrades(bot, msg, &bank_data, banker_id).await;
        }
        _ => {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
    }
}

async fn show_bank_upgrades(bot: &BotClient, msg: &Message, bank_data: &Value, banker_id: i64) {
    let capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    let fmt = |key: &str| {
        let (field, base_price, _) = upgrade_cfg(key).unwrap();
        let lvl = bank_data.get(field).and_then(|v| v.as_i64()).unwrap_or(0);
        let status = if lvl < MAX_UPGRADE_LEVEL {
            format!("{lvl}/{MAX_UPGRADE_LEVEL}")
        } else {
            "МАКС.".into()
        };
        let price_str = if lvl < MAX_UPGRADE_LEVEL {
            format!("{} сыр.", base_price * (lvl + 1))
        } else {
            "—".into()
        };
        (lvl, status, price_str)
    };
    let (armor_lvl, armor_st, armor_pr) = fmt("armor");
    let (earn_lvl, earn_st, earn_pr) = fmt("earn");
    let (banker_lvl, banker_st, banker_pr) = fmt("banker");
    let (market_lvl, market_st, market_pr) = fmt("market");
    let (sec_lvl, sec_st, sec_pr) = fmt("sec");

    let text = format!(
        "⬆️ <b>Улучшения банка</b>\nКапитал: <b>{capital}</b> сыр.\n\n\
         🛡 <b>Броневики (Инкассация)</b>: Ур. {armor_st}\n<i>Снижает начальный риск нападения при /incass.</i>\nЦена: {armor_pr}\n\n\
         💼 <b>Вместимость мешков</b>: Ур. {earn_st}\n<i>+10% к добыче при инкассации за уровень.</i>\nЦена: {earn_pr}\n\n\
         👔 <b>Доля Банкира</b>: Ур. {banker_st}\n<i>+5% к вашей личной премии от инкассации.</i>\nЦена: {banker_pr}\n\n\
         📈 <b>Маркетинг (Субсидии)</b>: Ур. {market_st}\n<i>+20% к ежедневным субсидиям ЦБ.</i>\nЦена: {market_pr}\n\n\
         🔐 <b>Сейфовая Охрана</b>: Ур. {sec_st}\n<i>Снижает шанс кражи через /steal (до 5% при макс ур).</i>\nЦена: {sec_pr}"
    );
    let mut b = InlineKeyboardBuilder::new();
    if armor_lvl < MAX_UPGRADE_LEVEL {
        b = b.button("🛡 Броневики", format!("bstat_buyupg_armor_{banker_id}"));
    }
    if earn_lvl < MAX_UPGRADE_LEVEL {
        b = b.button("💼 Вместимость", format!("bstat_buyupg_earn_{banker_id}"));
    }
    if banker_lvl < MAX_UPGRADE_LEVEL {
        b = b.button("👔 Доля", format!("bstat_buyupg_banker_{banker_id}"));
    }
    if market_lvl < MAX_UPGRADE_LEVEL {
        b = b.button("📈 Маркетинг", format!("bstat_buyupg_market_{banker_id}"));
    }
    if sec_lvl < MAX_UPGRADE_LEVEL {
        b = b.button("🔐 Охрана", format!("bstat_buyupg_sec_{banker_id}"));
    }
    let kb = b
        .button("⬅️ Назад", format!("bstat_main_{banker_id}"))
        .adjust(2)
        .as_markup();
    safe_edit_bank_msg(bot, msg, text, kb).await;
}

async fn show_bank_schemes(bot: &BotClient, msg: &Message, bank_data: &Value, banker_id: i64) {
    let current_time = now_secs() as i64;
    let audit_until = bank_data.get("audit_risk_until").and_then(|v| v.as_i64()).unwrap_or(0);
    let audit_status = if current_time > audit_until {
        "🟢 Чист"
    } else {
        "🔴 ПРОВЕРКА ЦБ (Риск штрафа!)"
    };
    let lobby_until = bank_data.get("lobby_until").and_then(|v| v.as_i64()).unwrap_or(0);
    let lobby_type = bank_data.get("lobby_type").and_then(|v| v.as_str()).unwrap_or("none");
    let lobby_status = if current_time < lobby_until {
        let lbl = match lobby_type {
            "golden" => "🌟 Золотой Век (+20% ко всему)",
            "tax" => "📉 Налоговый Рай (-50% налог)",
            "work" => "🏭 Индустриализация (+40% к работе)",
            "crime" => "🥷 Амнистия (Крайм-буст)",
            _ => "Неизвестно",
        };
        format!("✅ Активно: {lbl}")
    } else {
        "⚪️ Нет активных программ".into()
    };

    let capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    let oil_barrels = bank_data.get("oil_barrels").and_then(|v| v.as_i64()).unwrap_or(1000);
    let wadiya_line = if is_shabby_bank(Some(bank_data), Some(banker_id)) {
        format!("🛢 Резиденция: <b>Вадия • Aladeen Oil Tower</b> (<code>{}</code> барр.)\n", format_spaces(oil_barrels))
    } else {
        String::new()
    };
    let b_name = escape_html(bank_data.get("name").and_then(|v| v.as_str()).unwrap_or("Банк"));

    let text = format!(
        "💼 <b>Теневые и политические схемы: {b_name}</b>\n\n\
         💰 Капитал: <b>{}</b> сыр.\n{wadiya_line}\
         🕵️ Статус аудита: {audit_status}\n\
         📢 Статус лобби: {lobby_status}\n\n\
         📈 <b>Управление Инвестициями</b>\n<i>Разместите капитал в фондах разной степени риска.</i>\n\n\
         🖨 <b>Печатный станок</b>\n<i>Мгновенная эмиссия {FORGE_AMOUNT} сыр. Это вызовет интерес ЦБ.</i>\n\n\
         🕵️ <b>Теневой аудит</b>\n<i>Команда: <code>аудит [ID/реплай]</code> для поиска «грязных» денег.</i>\n\n\
         📢 <b>Политическое Лоббирование</b>\n<i>Продвигайте законы, выгодные вашему банку или чату.</i>\n",
        format_spaces(capital)
    );
    let kb = InlineKeyboardBuilder::new()
        .button("📈 Инвестиции", format!("bstat_invmenu_{banker_id}"))
        .button("🖨 Включить станок", format!("bstat_forge_{banker_id}"))
        .button("📢 Лоббирование", format!("bstat_lobbymenu_{banker_id}"))
        .button("⬅️ Назад", format!("bstat_main_{banker_id}"))
        .adjust(2)
        .as_markup();
    safe_edit_bank_msg(bot, msg, text, kb).await;
}

async fn show_lobbying_menu(bot: &BotClient, msg: &Message, banker_id: i64) {
    let g = lobby_cfg("golden").unwrap();
    let t = lobby_cfg("tax").unwrap();
    let w = lobby_cfg("work").unwrap();
    let c = lobby_cfg("crime").unwrap();
    let text = format!(
        "📢 <b>Центр Политического Лоббирования</b>\n\n\
         Выберите программу для продвижения в правительстве:\n\n\
         1️⃣ <b>Золотой Век</b>\n<i>+20% прибыли ко всем действиям (/bonus, /work, /crime) для всего чата.</i>\n💰 Цена: <b>{}</b> | ⏱ {} ч\n\n\
         2️⃣ <b>Налоговый Рай</b>\n<i>Снижает глобальный налог на переводы и бонусы на 50%.</i>\n💰 Цена: <b>{}</b> | ⏱ {} ч\n\n\
         3️⃣ <b>План Индустриализации</b>\n<i>+40% прибыли только от работы (/work). Идеально для поднятия экономики.</i>\n💰 Цена: <b>{}</b> | ⏱ {} ч\n\n\
         4️⃣ <b>Криминальная Амнистия</b>\n<i>+20% шанс успеха крайма и -80% штрафы при поимке.</i>\n💰 Цена: <b>{}</b> | ⏱ {} ч",
        format_spaces(g.0), g.1,
        format_spaces(t.0), t.1,
        format_spaces(w.0), w.1,
        format_spaces(c.0), c.1,
    );
    let kb = InlineKeyboardBuilder::new()
        .button("1️⃣ Золотой Век", format!("bstat_actlobby_golden_{banker_id}"))
        .button("2️⃣ Налоговый Рай", format!("bstat_actlobby_tax_{banker_id}"))
        .button("3️⃣ Индустрия", format!("bstat_actlobby_work_{banker_id}"))
        .button("4️⃣ Амнистия", format!("bstat_actlobby_crime_{banker_id}"))
        .button("⬅️ К схемам", format!("bstat_schemes_{banker_id}"))
        .adjust(2)
        .as_markup();
    safe_edit_bank_msg(bot, msg, text, kb).await;
}

async fn show_investment_menu(bot: &BotClient, msg: &Message, banker_id: i64) {
    let s = invest_cfg("safe").unwrap();
    let m = invest_cfg("mid").unwrap();
    let r = invest_cfg("risk").unwrap();
    let text = format!(
        "📈 <b>Инвестиционный Портфель Банка</b>\n\n\
         Разместите капитал ({}% от текущего, макс. <b>{}</b> сыр., раз в {} мин.):\n\n\
         🏛 <b>Гос. Облигации</b>\n<i>Минимальный риск, стабильный доход.</i>\n💰 Профит: <b>+{}%</b> | 🎯 Шанс: <b>{}%</b>\n\n\
         🚀 <b>Венчурный Фонд</b>\n<i>Инвестиции в технологические стартапы.</i>\n💰 Профит: <b>+{}%</b> | 🎯 Шанс: <b>{}%</b>\n\n\
         💎 <b>Крипто-Арбитраж</b>\n<i>Высокорисковые операции на бирже.</i>\n💰 Профит: <b>+{}%</b> | 🎯 Шанс: <b>{}%</b>",
        (INVEST_RATIO * 100.0) as i64,
        format_spaces(INVEST_MAX_STAKE),
        INVEST_COOLDOWN / 60,
        (s.1 * 100.0) as i64, (s.0 * 100.0) as i64,
        (m.1 * 100.0) as i64, (m.0 * 100.0) as i64,
        (r.1 * 100.0) as i64, (r.0 * 100.0) as i64,
    );
    let kb = InlineKeyboardBuilder::new()
        .button("🏛 Облигации", format!("bstat_doinv_safe_{banker_id}"))
        .button("🚀 Венчур", format!("bstat_doinv_mid_{banker_id}"))
        .button("💎 Крипто", format!("bstat_doinv_risk_{banker_id}"))
        .button("⬅️ К схемам", format!("bstat_schemes_{banker_id}"))
        .adjust(1)
        .as_markup();
    safe_edit_bank_msg(bot, msg, text, kb).await;
}

// ───────────────────────── /incass ─────────────────────────
pub async fn cmd_incass(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let reply_cid = message.chat.id;
    let user_id = user.id;
    let chat_id = state.user_mgr.resolve_chat_id(reply_cid, user_id);

    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    if !data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot.send_html(reply_cid, "❌ Эта команда доступна только банкирам.").await;
        return;
    }

    let sick = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data)).await;
    if sick.iter().any(|d| d == "hepatitis") {
        let _ = bot
            .send_html(reply_cid, "🦠 <b>Гепатит</b>: Вы госпитализированы. Доступ к управлению банком временно закрыт.")
            .await;
        return;
    }

    let Some(init_bank) = get_bank_info(state, chat_id, &user_id.to_string()).await else {
        let _ = bot.send_html(reply_cid, "❌ У вас нет открытого банка.").await;
        return;
    };
    let actual_banker_id = init_bank.get("banker_id").and_then(|v| v.as_i64()).unwrap_or(user_id);

    let bank_lock = state.get_bank_lock(chat_id, actual_banker_id);
    let _bg = bank_lock.lock().await;

    let Some(bank_data) = get_bank_info(state, chat_id, &actual_banker_id.to_string()).await else {
        let _ = bot.send_html(reply_cid, "❌ У вас нет открытого банка.").await;
        return;
    };

    let current_time = now_secs() as i64;
    let last_time = bank_data.get("incass_last_time").and_then(|v| v.as_i64()).unwrap_or(0);
    if current_time - last_time < INCASS_COOLDOWN {
        drop(_bg);
        let rem_min = (INCASS_COOLDOWN - (current_time - last_time)) / 60;
        let _ = bot
            .send_html(reply_cid, format!("🚛 Машины на техобслуживании. Следующий рейс будет доступен через {rem_min} мин."))
            .await;
        return;
    }
    if bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0) < INCASS_MIN_CAPITAL {
        drop(_bg);
        let _ = bot
            .send_html(reply_cid, format!("❌ В капитале банка должно быть минимум {INCASS_MIN_CAPITAL} сыроежек (залог на случай ремонта)."))
            .await;
        return;
    }
    if data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) < INCASS_MIN_BALANCE {
        drop(_bg);
        let _ = bot
            .send_html(reply_cid, format!("❌ У вас на личном счету должно быть минимум {INCASS_MIN_BALANCE} сыр. для оплаты личной страховки рейса."))
            .await;
        return;
    }

    let mut m = Map::new();
    m.insert("incass_last_time".into(), json!(current_time));
    create_or_update_bank(state, chat_id, actual_banker_id, m).await;

    let lvl_armor = bank_data.get("upgrade_armor").and_then(|v| v.as_i64()).unwrap_or(0);
    let base_risk = (INCASS_BASE_RISK - (lvl_armor * 2)).max(INCASS_MIN_RISK);
    let lvl_earnings = bank_data.get("upgrade_earnings").and_then(|v| v.as_i64()).unwrap_or(0);
    let earning_mult = 1.0 + (lvl_earnings as f64 * 0.1);

    let (start_money, next_risk_jump) = {
        let mut rng = rand::thread_rng();
        (
            (rng.gen_range(INCASS_REWARD_MIN..=INCASS_REWARD_MAX) as f64 * earning_mult) as i64,
            rng.gen_range(5..=25),
        )
    };

    let incass_id = format!("incass_{chat_id}_{actual_banker_id}");
    state.active_incass.insert(
        incass_id,
        IncassSession {
            money: start_money,
            risk: base_risk,
            step: 1,
            earning_mult,
            next_jump: next_risk_jump,
        },
    );
    drop(_bg);

    let kb = InlineKeyboardBuilder::new()
        .button("🛣 Ехать на следующую точку", format!("incass_next_{actual_banker_id}"))
        .button("🏦 Вернуться в банк", format!("incass_cashout_{actual_banker_id}"))
        .adjust(1)
        .as_markup();

    let _ = bot
        .send_message(
            SendMessageParams::new(
                reply_cid,
                format!(
                    "🚛 <b>Рейс инкассаторов начат!</b>\n\n\
                     📍 Точка 1 пройдена.\n\
                     💰 Собрано: <b>{start_money}</b> сыр.\n\
                     🚨 Текущий риск: <b>{base_risk}%</b> (Прыжок на след. шаге: +{next_risk_jump}%)\n\n\
                     Что делаем дальше?"
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cb_incass(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    if parts.len() < 3 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let action = parts[1];
    let Ok(banker_id) = parts[2].parse::<i64>() else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    let Some(msg) = &cb.message else { return };
    let chat_id = state.user_mgr.resolve_chat_id(msg.chat.id, banker_id);
    let bank_lock = state.get_bank_lock(chat_id, banker_id);
    let _bg = bank_lock.lock().await;

    let bank_data = get_bank_info(state, chat_id, &banker_id.to_string()).await;
    if bank_data
        .as_ref()
        .is_some_and(|b| !is_user_bank_owner(b, banker_id, cb.from.id))
        && cb.from.id != banker_id
    {
        drop(_bg);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Это не ваш рейс!"), true)
            .await;
        return;
    }

    let incass_id = format!("incass_{chat_id}_{banker_id}");
    let Some((_, mut session)) = state.active_incass.remove(&incass_id) else {
        drop(_bg);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(msg.chat.id, msg.message_id, "❌ Этот рейс уже завершён."))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    let Some(b_data) = bank_data else {
        drop(_bg);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                msg.chat.id,
                msg.message_id,
                "❌ Банк больше не существует. Рейс отменён.",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };

    let lvl_banker = b_data.get("upgrade_banker").and_then(|v| v.as_i64()).unwrap_or(0);
    let banker_cut = INCASS_BANKER_BASE_CUT + (lvl_banker as f64 * INCASS_BANKER_LVL_CUT);
    let cap = b_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);

    if action == "cashout" {
        let banker_profit = (session.money as f64 * banker_cut) as i64;
        let bank_profit = session.money - banker_profit;
        let mut m = Map::new();
        m.insert("capital".into(), json!(cap.saturating_add(bank_profit)));
        create_or_update_bank(state, chat_id, banker_id, m).await;
        let _ = state.user_mgr.update_user_balance(chat_id, banker_id, banker_profit, None).await;
        drop(_bg);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                msg.chat.id,
                msg.message_id,
                format!(
                    "🏦 <b>Машина благополучно вернулась!</b>\n\n\
                     Общий куш: <b>{}</b> сыр.\n\
                     💼 Капитал банка пополнен на: <b>{bank_profit}</b> сыр.\n\
                     💵 Личная премия банкира: <b>{banker_profit}</b> сыр.",
                    session.money
                ),
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if action == "next" {
        session.risk = (session.risk + session.next_jump).min(INCASS_MAX_RISK);
        let current_risk = session.risk;
        let (caught, total_penalty, add_money, next_risk_jump) = {
            let mut rng = rand::thread_rng();
            (
                rng.gen_range(1..=100) <= current_risk,
                rng.gen_range(INCASS_PENALTY_MIN..=INCASS_PENALTY_MAX),
                (rng.gen_range(INCASS_REWARD_MIN..=INCASS_REWARD_MAX) as f64 * session.earning_mult) as i64,
                rng.gen_range(5..=25),
            )
        };

        if caught {
            let bank_penalty = total_penalty / 2;
            let personal_penalty = total_penalty - bank_penalty;
            let mut m = Map::new();
            m.insert("capital".into(), json!((cap - bank_penalty).max(0)));
            create_or_update_bank(state, chat_id, banker_id, m).await;
            let _ = state
                .user_mgr
                .update_user_balance(chat_id, banker_id, -personal_penalty, Some(0))
                .await;
            drop(_bg);
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(
                    msg.chat.id,
                    msg.message_id,
                    format!(
                        "💥 <b>НАПАДЕНИЕ ОПГ! (Шанс был {current_risk}%)</b>\n\n\
                         Вооруженные бандиты подорвали броневик и украли все собранные <b>{}</b> сыр.\n\n\
                         💸 Банк оплатил часть ремонта: <b>-{bank_penalty}</b> сыр. из капитала.\n\
                         💸 Вы оплатили остаток из своего кармана: <b>-{personal_penalty}</b> сыр.",
                        session.money
                    ),
                ))
                .await;
        } else {
            session.step += 1;
            session.money = session.money.saturating_add(add_money);
            session.next_jump = next_risk_jump;
            let step = session.step;
            let money = session.money;
            state.active_incass.insert(incass_id, session);
            drop(_bg);
            let kb = InlineKeyboardBuilder::new()
                .button("🛣 Ехать на следующую точку", format!("incass_next_{banker_id}"))
                .button("🏦 Вернуться в банк", format!("incass_cashout_{banker_id}"))
                .adjust(1)
                .as_markup();
            let _ = bot
                .edit_message_text(
                    EditMessageTextParams::new(
                        msg.chat.id,
                        msg.message_id,
                        format!(
                            "🚛 <b>Рейс продолжается...</b>\n\n\
                             📍 Точка {step} пройдена.\n\
                             💰 Найдено: +{add_money}\n\
                             💵 Всего в кузове: <b>{money}</b> сыр.\n\
                             🚨 Текущий риск: <b>{current_risk}%</b> (Прыжок на след. шаге: +{next_risk_jump}%)\n\n\
                             Рискуем дальше?"
                        ),
                    )
                    .markup(Some(kb)),
                )
                .await;
        }
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

// ───────────────────────── ТЕНЕВОЙ АУДИТ ─────────────────────────
pub async fn cmd_shadow_audit(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let reply_cid = message.chat.id;
    let user_id = user.id;
    let chat_id = state.user_mgr.resolve_chat_id(reply_cid, user_id);

    let Some(init_bank) = get_bank_info(state, chat_id, &user_id.to_string()).await else {
        let _ = bot.send_html(reply_cid, "❌ Эта команда доступна только банкирам.").await;
        return;
    };
    let actual_banker_id = init_bank.get("banker_id").and_then(|v| v.as_i64()).unwrap_or(user_id);

    let (target_id, is_bot) = if let Some(rep) = &message.reply_to_message {
        let Some(tu) = &rep.from else { return };
        (tu.id, tu.is_bot)
    } else if let Some(arg) = raw_args.split_whitespace().next() {
        if let Ok(id) = arg.parse::<i64>() {
            (id, false)
        } else {
            let _ = bot.send_html(reply_cid, "Неверный ID пользователя.").await;
            return;
        }
    } else {
        let _ = bot.send_html(reply_cid, "Использование: <code>аудит [ID/реплай]</code>").await;
        return;
    };

    if target_id == user_id {
        let _ = bot.send_html(reply_cid, "Вы не можете провести аудит самого себя.").await;
        return;
    }
    if is_bot || state.config.creator_ids.contains(&target_id) || target_id == state.config.creator_id {
        let _ = bot.send_html(reply_cid, "🛡 Неприкосновенная цель для теневого аудита.").await;
        return;
    }

    let Ok(target_data) = state.user_mgr.get_user_data(chat_id, target_id, None, None).await else {
        let _ = bot.send_html(reply_cid, "Пользователь не найден.").await;
        return;
    };
    let target_balance = target_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if target_balance < AUDIT_MIN_TARGET_BALANCE {
        let _ = bot.send_html(reply_cid, "У цели слишком мало денег для аудита.").await;
        return;
    }

    let bank_lock = state.get_bank_lock(chat_id, actual_banker_id);
    let _bg = bank_lock.lock().await;

    let Some(bank_data) = get_bank_info(state, chat_id, &actual_banker_id.to_string()).await else {
        drop(_bg);
        let _ = bot.send_html(reply_cid, "❌ Эта команда доступна только банкирам.").await;
        return;
    };

    let current_time = now_secs() as i64;
    let last_audit = bank_data.get("last_audit_time").and_then(|v| v.as_i64()).unwrap_or(0);
    if current_time - last_audit < AUDIT_COOLDOWN {
        drop(_bg);
        let rem = (AUDIT_COOLDOWN - (current_time - last_audit)) / 60;
        let _ = bot
            .send_html(reply_cid, format!("⏳ Ваши аудиторы еще заняты прошлым делом. Попробуйте через {rem} мин."))
            .await;
        return;
    }

    let mut m = Map::new();
    m.insert("last_audit_time".into(), json!(current_time));
    let success = { rand::thread_rng().gen::<f64>() < AUDIT_SUCCESS_CHANCE };
    let cap = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    let target_name = escape_html(
        target_data
            .get("full_name")
            .and_then(|v| v.as_str())
            .unwrap_or(&format!("ID:{target_id}")),
    );

    if success {
        let confiscate = ((target_balance as f64 * AUDIT_CONFISCATE_RATE) as i64).min(AUDIT_CONFISCATE_MAX);
        if confiscate <= 0 {
            create_or_update_bank(state, chat_id, actual_banker_id, m).await;
            drop(_bg);
            let _ = bot.send_html(reply_cid, "🕵️ Аудит не дал значимых результатов.").await;
            return;
        }
        m.insert("capital".into(), json!(cap.saturating_add(confiscate)));
        create_or_update_bank(state, chat_id, actual_banker_id, m).await;
        let _ = state.user_mgr.update_user_balance(chat_id, target_id, -confiscate, Some(0)).await;
        drop(_bg);
        let _ = bot
            .send_html(
                reply_cid,
                format!(
                    "🕵️ <b>ТЕНЕВОЙ АУДИТ ЗАВЕРШЕН!</b>\n\n\
                     Ваши люди нашли неучтенные средства у <b>{target_name}</b>.\n\
                     💼 В капитал банка конфисковано: <b>{confiscate}</b> сыр.!"
                ),
            )
            .await;
    } else {
        m.insert("capital".into(), json!((cap - AUDIT_FAIL_PENALTY).max(0)));
        create_or_update_bank(state, chat_id, actual_banker_id, m).await;
        drop(_bg);
        let _ = bot
            .send_html(
                reply_cid,
                format!(
                    "🕵️ <b>АУДИТ ПРОВАЛЕН!</b>\n\n\
                     Игрок <b>{target_name}</b> оказался чист, а ваши действия сочли давлением.\n\
                     💸 Банк выплатил компенсацию и штрафы: <b>{AUDIT_FAIL_PENALTY}</b> сыр."
                ),
            )
            .await;
    }
}

// ───────────────────────── ЛОББИ-БЛЭКЛИСТ ─────────────────────────
pub async fn cmd_lobby_blacklist(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    unban: bool,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    let reply_cid = message.chat.id;
    let user_id = user.id;
    let chat_id = state.user_mgr.resolve_chat_id(reply_cid, user_id);

    let Some(init_bank) = get_bank_info(state, chat_id, &user_id.to_string()).await else {
        let _ = bot.send_html(reply_cid, "❌ Эта команда доступна только банкирам.").await;
        return;
    };
    let actual_banker_id = init_bank.get("banker_id").and_then(|v| v.as_i64()).unwrap_or(user_id);

    let action_name = if unban { "разбан" } else { "бан" };
    let target_id = if let Some(rep) = &message.reply_to_message {
        let Some(tu) = &rep.from else { return };
        tu.id
    } else if let Some(arg) = raw_args.split_whitespace().next() {
        if let Ok(id) = arg.parse::<i64>() {
            id
        } else {
            let _ = bot.send_html(reply_cid, "Неверный ID пользователя.").await;
            return;
        }
    } else {
        let _ = bot
            .send_html(reply_cid, format!("Использование: <code>лобби {action_name} [ID/реплай]</code>"))
            .await;
        return;
    };

    let bank_lock = state.get_bank_lock(chat_id, actual_banker_id);
    let _bg = bank_lock.lock().await;
    let Some(bank_data) = get_bank_info(state, chat_id, &actual_banker_id.to_string()).await else {
        drop(_bg);
        let _ = bot.send_html(reply_cid, "❌ Эта команда доступна только банкирам.").await;
        return;
    };

    let mut blacklist: Vec<i64> = bank_data
        .get("lobby_blacklist")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();

    if !unban {
        if !blacklist.contains(&target_id) {
            blacklist.push(target_id);
            let mut m = Map::new();
            m.insert("lobby_blacklist".into(), json!(blacklist));
            create_or_update_bank(state, chat_id, actual_banker_id, m).await;
            drop(_bg);
            let _ = bot
                .send_html(
                    reply_cid,
                    format!("🚫 Пользователь <b>{target_id}</b> добавлен в черный список лоббирования. Он не будет получать бонус +20%."),
                )
                .await;
        } else {
            drop(_bg);
            let _ = bot.send_html(reply_cid, "Пользователь уже в списке.").await;
        }
    } else if let Some(pos) = blacklist.iter().position(|x| *x == target_id) {
        blacklist.remove(pos);
        let mut m = Map::new();
        m.insert("lobby_blacklist".into(), json!(blacklist));
        create_or_update_bank(state, chat_id, actual_banker_id, m).await;
        drop(_bg);
        let _ = bot
            .send_html(reply_cid, format!("✅ Пользователь <b>{target_id}</b> удален из черного списка лоббирования."))
            .await;
    } else {
        drop(_bg);
        let _ = bot.send_html(reply_cid, "Пользователь не найден в черном списке.").await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_bank_matching_works() {
        assert_eq!(clean_bank_name("СберЁжка!"), "сберйожка");
        assert!(is_name_match("сбербанк", "СберБанк Про"));
        assert!(is_name_match("вадия", "Вадия VIP"));
        assert_eq!(levenshtein("банк", "банка"), 1);
    }
}
