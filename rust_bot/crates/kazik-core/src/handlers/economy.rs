use kazik_db::user_manager::{
    now_secs, record_unsettled_transfer, BASE_BONUS, BIZ_COUNT_CAP, BIZ_LEVEL_BONUS,
    BONUS_COOLDOWN, DAILY_COOLDOWN,
};
use kazik_tg::{
    BotClient, CallbackQuery, ChatPermissions, EditMessageReplyMarkupParams, EditMessageTextParams,
    InlineKeyboardBuilder, Message, SendMessageParams,
};
use rand::seq::SliceRandom;
use rand::Rng;
use serde_json::{json, Value};

use crate::diseases::get_active_diseases;
use crate::economy_utils::calculate_progressive_tax;
use crate::escape::escape_html;
use crate::prestige::{get_prestige_perks, get_tier};
use crate::seasons::{apply_season_logic, get_glitch_text, get_season_config};
use crate::shop_catalog::{find_item, ItemAction};
use crate::state::{AppState, PendingMiniGame};
use crate::utils::{format_spaces, format_time_left};

const WORK_COOLDOWN: f64 = 1800.0;
const CRIME_COOLDOWN: f64 = 3600.0;
const ROB_BANK_COOLDOWN: f64 = 43_200.0;
const BANK_ROB_IMMUNITY_TIME: f64 = 14_400.0;
const MAX_BANK_ROB_LOOT: i64 = 15_000_000;
const MIN_BANK_ROB_LOOT: i64 = 100_000;
const GAME_TTL: f64 = 60.0;

fn parse_bank_name(val: Option<&Value>) -> Option<i64> {
    val.and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
    })
}

fn calc_commission(amount: i64, tax_percent: i64) -> i64 {
    if tax_percent <= 0 || amount <= 0 {
        return 0;
    }
    let c = ((amount as f64) * (tax_percent as f64) / 100.0) as i64;
    if c > 0 {
        c
    } else {
        1
    }
}

fn max_amount_for_balance(balance: i64, tax_percent: i64) -> i64 {
    if balance <= 0 {
        return 0;
    }
    if tax_percent <= 0 {
        return balance;
    }
    let mut amount = ((balance as f64) / (1.0 + (tax_percent as f64) / 100.0)) as i64;
    while amount > 0 && amount + calc_commission(amount, tax_percent) > balance {
        amount -= 1;
    }
    amount.max(0)
}

pub async fn cmd_start(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());

    let _ = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), user.username.as_deref())
        .await;

    let mut markup = None;
    let mut hint = "\n\n🍄 <code>/v2</code> — открыть новое приложение своего чата.";

    if message.chat.is_private() {
        if let Some(primary) = state.user_mgr.load_user_primary_chat(user_id).await {
            if primary < 0 && state.v2_settings.enabled(&state.db, primary).await {
                markup = state
                    .v2_links
                    .webapp_markup(&state.config, primary, "🍄 Открыть Казик");
            }
        }
        if markup.is_none() {
            hint = "\n\n🍄 Для Mini App напиши <code>/v2</code> в своей группе.";
        }
    } else if state.v2_settings.enabled(&state.db, chat_id).await {
        markup = state
            .v2_links
            .open_markup(&state.config, chat_id, "🍄 Открыть Казик");
    }

    let text = format!(
        "👋 <b>Привет, {full_name}!</b>\n\n\
         Я бот для экономики и мини-игр! Твой стартовый баланс — <b>500</b> сыроежек.\n\n\
         Пиши <code>/help</code> чтобы увидеть список всех команд.{hint}"
    );
    let _ = bot
        .send_message(SendMessageParams::new(chat_id, text).markup(markup))
        .await;
}

pub async fn cmd_help(bot: &BotClient, message: &Message) {
    let text = concat!(
        "📜 <b>ПОЛНЫЙ СПИСОК КОМАНД БОТА</b> 📜\n\n",
        "🚀 <b>ПОСЛЕДНИЕ ОБНОВЛЕНИЯ:</b>\n",
        "• 🎁 <b>Бесплатный кейс (12ч):</b> <code>/бк</code> или <code>бесплатный кейс</code> — Забирай подарок раз в 12 часов!\n",
        "• 🎴 <b>Коллекция карточек свинок (200 шт):</b> <code>/cases</code>, <code>/inv</code>, <code>/collection</code>\n",
        "• 🧪 <b>Апгрейдер Дикторов:</b> <code>/banya_craft</code> — Крафти улучшенные версии дикторов (3 в 1, шанс 85%)!\n",
        "• 🗣 <b>TTS-Озвучка Дикторов:</b> <code>/banya_dictor</code> — Озвучка предсказания диктора голосовым сообщением!\n",
        "• 🛡 <b>Защита Дикторов:</b> Дикторы не сгорают при вайпах и сбросах экономики!\n",
        "• 📦 <b>Массовая продажа в /inv:</b> Выбор количества при продаже предметов (<code>1</code>, <code>5</code>, <code>10</code>, <code>50</code>, <code>Все</code>)!\n",
        "• 🤖 <b>ИИ-Противник (Версия 3):</b> Обыграй ИИ в <code>/rps</code>!\n",
        "• 🃏 <b>Умный Блэкджек:</b> <code>/bj</code> — Дилер подстраивается под твой стиль на основе прогнозов ИИ!\n",
        "• 📈 <b>Краш-Авиатор:</b> <code>/crash</code>\n",
        "• 🃏 <b>Видео-Покер:</b> <code>/poker</code>\n",
        "• 📈 <b>Фондовая Биржа:</b> <code>/stocks</code>\n",
        "• 📅 <b>Сезоны:</b> <code>/season</code> — Дикторы Тайний Баний!\n\n",
        "💰 <b>ЭКОНОМИКА И БАНК:</b>\n",
        "<code>/profile</code> — Профиль.\n",
        "<code>/bank</code> — Меню банков.\n",
        "<code>/bank_offshore</code> — Скрыть счёт.\n",
        "<code>ограбить банк [Имя]</code> — Кража из банка.\n",
        "<code>/bonus</code> — Доход с бизнесов.\n",
        "<code>/work</code>, <code>/crime</code> — Работа и криминал.\n",
        "<code>/pay [сумма|all]</code> — Перевод (реплай).\n",
        "<code>долг [сумма] [%]</code> — Дать в долг.\n",
        "<code>выплатить [сумма]</code> — Вернуть долг.\n",
        "<code>украсть</code> — Кража у игрока.\n\n",
        "📈 <b>БИРЖА:</b>\n",
        "<code>/stocks</code>, <code>/криптосыроежка</code>, <code>/createcoin</code>, <code>/cr_send</code>.\n\n",
        "🏦 <b>БАНКИРАМ:</b>\n",
        "<code>создать банк [Имя]</code>, <code>/bankrate</code>, <code>/bank_stats</code>, <code>кредит ...</code>.\n\n",
        "🛒 <b>МАГАЗИН:</b> <code>/shop</code>, <code>/inv</code>, <code>/skills</code>, <code>/pets</code>, <code>/feed</code>.\n\n",
        "🛡 <b>КЛАНЫ:</b> <code>/clan</code>, <code>Брак</code>, <code>Развод</code>, <code>Подарок</code>.\n\n",
        "🎰 <b>ИГРЫ:</b> <code>/jackpot</code>, <code>/rps</code>, <code>/poker</code>, <code>/crash</code>, <code>/bj</code>, <code>/slots</code>, <code>/roulette</code>, <code>Вызвать на дуэль</code>, <code>/lottery</code>.\n\n",
        "👮 <b>АДМИНКА:</b> <code>мут</code>, <code>бан</code>, <code>варн</code>, <code>повысить</code>, <code>+правила</code>.\n\n",
        "🎭 <b>РП:</b> <code>Обнять</code>, <code>Поцеловать</code>, <code>Ударить</code>, <code>/bio</code>, репутация — <code>+</code>."
    );
    let _ = bot.send_html(message.chat.id, text).await;
}

pub async fn cmd_balance(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let full_name = escape_html(&user.full_name());
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user.id, Some(&full_name), user.username.as_deref())
        .await
    else {
        return;
    };
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let is_vip = data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false);
    let vip_icon = if is_vip { " 👑 VIP" } else { "" };
    let _ = bot
        .send_html(
            chat_id,
            format!("💰 Твой баланс: <b>{balance}</b> сыроежек.{vip_icon}"),
        )
        .await;
}

async fn calc_transfer_tax(state: &AppState, chat_id: i64, user_id: i64, sender_data: &Value) -> i64 {
    let base_tax = state.tax_cache.get_global_tax(&state.db).await;
    let active_diseases =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(sender_data))
            .await;

    let neg_lvl = sender_data
        .get("skills")
        .and_then(|s| s.get("negotiation"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let pet_id = sender_data
        .get("pet")
        .and_then(|p| p.get("id"))
        .and_then(|v| v.as_str());
    let balance = sender_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);

    let mut tax = calculate_progressive_tax(&state.cache, balance, base_tax, neg_lvl, pet_id);
    if active_diseases.iter().any(|d| d == "herpes") {
        tax = tax.max(30);
    }
    tax.max(0)
}

pub async fn cmd_pay(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(sender) = &message.from else { return };
    let chat_id = message.chat.id;
    let sender_id = sender.id;
    let sender_name = escape_html(&sender.full_name());

    let Ok(sender_data) = state
        .user_mgr
        .get_user_data(chat_id, sender_id, Some(&sender_name), sender.username.as_deref())
        .await
    else {
        return;
    };
    if sender_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot.send_html(chat_id, "Ты в бане и не можешь переводить деньги.").await;
        return;
    }

    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(
                chat_id,
                "Ответь на сообщение человека, которому хочешь перевести сыроежки.\nИспользование: <code>/pay 100</code> или <code>/pay all</code>",
            )
            .await;
        return;
    };

    let Some(target_user) = &reply.from else {
        let _ = bot.send_html(chat_id, "Не удалось определить получателя.").await;
        return;
    };
    let target_name = escape_html(&target_user.full_name());
    if target_user.is_bot {
        let _ = bot.send_html(chat_id, "🤖 Ботам деньги не нужны.").await;
        return;
    }
    if target_user.id == sender_id {
        let _ = bot.send_html(chat_id, "🚫 Нельзя перевести деньги самому себе.").await;
        return;
    }

    let Some(amount_arg) = raw_args.split_whitespace().next() else {
        let _ = bot
            .send_html(chat_id, "Укажи сумму: <code>/pay 100</code> или <code>/pay all</code>")
            .await;
        return;
    };

    let balance = sender_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if balance <= 0 {
        let _ = bot.send_html(chat_id, "💸 У тебя нет денег для перевода.").await;
        return;
    }

    let Ok(target_data) = state
        .user_mgr
        .get_user_data(
            chat_id,
            target_user.id,
            Some(&target_name),
            target_user.username.as_deref(),
        )
        .await
    else {
        return;
    };

    let tax_percent = calc_transfer_tax(state, chat_id, sender_id, &sender_data).await;
    let amount_lower = amount_arg.to_lowercase();
    let amount = if matches!(amount_lower.as_str(), "all" | "всё" | "все" | "max") {
        let max_amt = max_amount_for_balance(balance, tax_percent);
        if max_amt <= 0 {
            let _ = bot
                .send_html(chat_id, "После уплаты налога отправлять нечего.")
                .await;
            return;
        }
        max_amt
    } else {
        let Ok(parsed) = amount_arg.parse::<i64>() else {
            let _ = bot
                .send_html(chat_id, "Сумма должна быть числом или <code>all</code>.")
                .await;
            return;
        };
        if parsed <= 0 {
            let _ = bot.send_html(chat_id, "Сумма должна быть больше нуля.").await;
            return;
        }
        if parsed > 10_000_000_000 {
            let _ = bot.send_html(chat_id, "Слишком большая сумма.").await;
            return;
        }
        parsed
    };

    let commission = calc_commission(amount, tax_percent);
    let total_cost = amount + commission;

    if balance < total_cost {
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "💸 Недостаточно средств.\nТребуется: <b>{total_cost}</b> (перевод {amount} + налог {commission}).\nНа балансе: <b>{balance}</b>.\nНалог: <b>{tax_percent}%</b>."
                ),
            )
            .await;
        return;
    }

    // 1h Prestige starting capital anti-abuse freeze
    let last_prestige = sender_data
        .get("last_prestige_time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if now_secs() - last_prestige < 3600.0 {
        let p_lvl = sender_data
            .get("prestige_level")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let start_bonus = get_tier(p_lvl).map(|t| t.starting_bonus).unwrap_or(0);
        if balance - total_cost < start_bonus {
            let _ = bot
                .send_html(
                    chat_id,
                    "🔒 Стартовый капитал Престижа заморожен от передачи другим игрокам (действует анти-абуз защита на 1 час после перерождения). Инвестируйте его в покупку бизнесов или улучшений!",
                )
                .await;
            return;
        }
    }

    // Prestige transfer cap on recipient
    let target_prestige = target_data
        .get("prestige_level")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let max_allowed = match target_prestige {
        0 => 15_000_000,
        1 => 100_000_000,
        2 => 500_000_000,
        3 => 2_000_000_000,
        4 => 10_000_000_000,
        _ => 50_000_000_000,
    };
    if amount > max_allowed {
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "🚫 Получатель ранга Престиж {target_prestige} не может принимать разовые переводы свыше <b>{}</b> сыр. (защита от накрутки и перелива капитала).",
                    format_spaces(max_allowed)
                ),
            )
            .await;
        return;
    }

    let human_admins: Vec<i64> = match bot.get_chat_administrators(chat_id).await {
        Ok(list) => list
            .into_iter()
            .filter(|m| !m.user.is_bot)
            .map(|m| m.user.id)
            .collect(),
        Err(_) => Vec::new(),
    };

    // Atomic under deterministic user lock order
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, sender_id);
    let (id1, id2) = state.user_mgr.ordered_user_pair(eff_cid, sender_id, target_user.id);
    let lock1 = state.user_mgr.get_user_lock(eff_cid, id1);
    let lock2 = state.user_mgr.get_user_lock(eff_cid, id2);
    let _g1 = lock1.lock().await;
    let _g2 = lock2.lock().await;

    let Ok(mut s_data) = state
        .user_mgr
        .get_user_data_locked(eff_cid, sender_id, None, None)
        .await
    else {
        return;
    };
    if s_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }
    let s_bal = s_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if s_bal < total_cost {
        drop(_g2);
        drop(_g1);
        let _ = bot
            .send_html(chat_id, "❌ Перевод не выполнен: Недостаточно средств для перевода.")
            .await;
        return;
    }
    // Re-check 1h Prestige starting capital freeze inside user lock against TOCTOU races
    let locked_last_prestige = s_data
        .get("last_prestige_time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if now_secs() - locked_last_prestige < 3600.0 {
        let p_lvl = s_data.get("prestige_level").and_then(|v| v.as_i64()).unwrap_or(0);
        let start_bonus = get_tier(p_lvl).map(|t| t.starting_bonus).unwrap_or(0);
        if s_bal - total_cost < start_bonus {
            drop(_g2);
            drop(_g1);
            let _ = bot
                .send_html(
                    chat_id,
                    "🔒 Стартовый капитал Престижа заморожен от передачи другим игрокам (действует анти-абуз защита на 1 час после перерождения). Инвестируйте его в покупку бизнесов или улучшений!",
                )
                .await;
            return;
        }
    }

    let Ok(mut t_data) = state
        .user_mgr
        .get_user_data_locked(eff_cid, target_user.id, None, None)
        .await
    else {
        return;
    };
    let locked_target_prestige = t_data
        .get("prestige_level")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let locked_max_allowed = match locked_target_prestige {
        0 => 15_000_000,
        1 => 100_000_000,
        2 => 500_000_000,
        3 => 2_000_000_000,
        4 => 10_000_000_000,
        _ => 50_000_000_000,
    };
    if amount > locked_max_allowed {
        drop(_g2);
        drop(_g1);
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "🚫 Получатель ранга Престиж {locked_target_prestige} не может принимать разовые переводы свыше <b>{}</b> сыр. (защита от накрутки и перелива капитала).",
                    format_spaces(locked_max_allowed)
                ),
            )
            .await;
        return;
    }

    let t_bal = t_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let Some(new_t_bal) = t_bal.checked_add(amount) else {
        drop(_g2);
        drop(_g1);
        let _ = bot
            .send_html(chat_id, "❌ Переполнение баланса получателя.")
            .await;
        return;
    };

    s_data["balance"] = json!(s_bal - total_cost);
    t_data["balance"] = json!(new_t_bal);
    record_unsettled_transfer(&mut t_data, amount);

    state.user_mgr.set_in_cache(eff_cid, sender_id, s_data.clone()).await;
    state.user_mgr.mark_dirty(eff_cid, sender_id);
    state.user_mgr.set_in_cache(eff_cid, target_user.id, t_data).await;
    state.user_mgr.mark_dirty(eff_cid, target_user.id);

    drop(_g2);
    drop(_g1);

    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, sender_id).await;
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, target_user.id).await;

    // Redirect commission to bank or human admins
    if commission > 0 {
        let bank_id = parse_bank_name(s_data.get("bank_name"));
        let mut redirected_to_bank = false;
        if let Some(bid) = bank_id {
            let b_lock = state.get_bank_lock(eff_cid, bid);
            let _bg = b_lock.lock().await;
            let b_path = format!("chats/{eff_cid}/banks/{bid}");
            if let Ok(Some(b_doc)) = state.db.get_doc(&b_path).await {
                let cap = b_doc.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
                let mut m = serde_json::Map::new();
                m.insert("capital".into(), json!(cap.saturating_add(commission)));
                crate::handlers::bank::create_or_update_bank(state, eff_cid, bid, m).await;
                crate::handlers::bank::invalidate_bank_cache(state, eff_cid, Some(bid), None);
                redirected_to_bank = true;
            }
        }
        if !redirected_to_bank && !human_admins.is_empty() {
            let per = commission / (human_admins.len() as i64);
            if per > 0 {
                for aid in human_admins {
                    let _ = state.user_mgr.update_user_balance(eff_cid, aid, per, None).await;
                }
            }
        }
    }

    let tax_note = if commission > 0 {
        let phrases = [
            format!("Налоговая откусила кусок в {commission} сыроежек."),
            format!("Гоблины-сборщики забрали {commission} сыроежек в казну."),
            format!("Крыша требует свою долю. Удержано {commission} сыроежек."),
            format!("Банкирский дом взял {commission} сыроежек за услуги."),
            format!("Местные рэкетиры взыскали налог: {commission} сыроежек."),
            format!("Комиссия в {commission} сыроежек ушла на развитие экономики."),
        ];
        let phrase = phrases.choose(&mut rand::thread_rng()).unwrap();
        format!("<i>{phrase}</i> (Налог {tax_percent}%).")
    } else {
        "Налог отменён — перевод дошёл без потерь.".to_string()
    };

    let _ = bot
        .send_html(
            chat_id,
            format!(
                "💸 <b>Успешный перевод!</b>\n\nОтправлено: <b>{amount}</b> сыроежек пользователю {target_name}.\n{tax_note}"
            ),
        )
        .await;
}

pub async fn cmd_bonus(state: &AppState, bot: &BotClient, message: &Message) {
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
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }

    let sick = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data)).await;
    if sick.iter().any(|d| d == "gonorrhea") {
        let _ = bot
            .send_html(chat_id, "🦠 Из-за болезни тебе отказано в бонусе.")
            .await;
        return;
    }

    let last_bonus = data
        .get("last_bonus_time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let now = now_secs();
    if user_id != state.config.creator_id && now - last_bonus < BONUS_COOLDOWN {
        let time_left = format_time_left((BONUS_COOLDOWN - (now - last_bonus)) as i64);
        let _ = bot
            .send_html(chat_id, format!("⏳ Бонус пока недоступен.\nОсталось {time_left}"))
            .await;
        return;
    }

    let secret = uuid::Uuid::new_v4().simple().to_string()[..16].to_string();
    let markup = InlineKeyboardBuilder::new()
        .button("🎁 Забрать бонус", format!("claim_bonus_{user_id}_{secret}"))
        .as_markup();
    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                "Нажмите кнопку ниже, чтобы забрать свой доход и бонус:",
            )
            .markup(Some(markup)),
        )
        .await;
}

async fn fetch_active_lobby_type(state: &AppState, chat_id: i64, user_id: i64, now: f64) -> String {
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let cache_key = format!("active_lobbies_{eff_cid}");
    let active_banks: Vec<Value> = if let Some(cached) = state.cache.get(&cache_key) {
        cached.as_array().cloned().unwrap_or_default()
    } else {
        let path = format!("chats/{eff_cid}/banks");
        match state.db.query_gt(&path, "lobby_until", now).await {
            Ok(active) => {
                let arr: Vec<Value> = active.into_iter().map(|(_, b)| b).collect();
                state
                    .cache
                    .set(cache_key, Value::Array(arr.clone()), Some(60.0));
                arr
            }
            Err(_) => Vec::new(),
        }
    };
    for b in active_banks {
        let until = b.get("lobby_until").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if until <= now {
            continue;
        }
        let blacklisted = b
            .get("lobby_blacklist")
            .and_then(|v| v.as_array())
            .is_some_and(|arr| arr.iter().any(|x| x.as_i64() == Some(user_id)));
        if blacklisted {
            continue;
        }
        let ltype = b
            .get("lobby_type")
            .and_then(|v| v.as_str())
            .unwrap_or("golden");
        if matches!(ltype, "golden" | "tax" | "work" | "crime") {
            return ltype.to_string();
        }
    }
    "none".to_string()
}

pub async fn cb_claim_bonus(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let cb_data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = cb_data.split('_').collect();
    if parts.len() < 4 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let Ok(target_uid) = parts[2].parse::<i64>() else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    if cb.from.id != target_uid {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Это не ваш бонус!"), true)
            .await;
        return;
    }

    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let full_name = escape_html(&cb.from.full_name());

    let pre = match state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    {
        Ok(d) => d,
        Err(_) => return,
    };
    let now = now_secs();
    if pre.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false)
        || (user_id != state.config.creator_id
            && now - pre.get("last_bonus_time").and_then(|v| v.as_f64()).unwrap_or(0.0)
                < BONUS_COOLDOWN)
    {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ Ты уже собирал доход недавно.",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    let base_tax = state.tax_cache.get_global_tax(&state.db).await;
    let active_diseases =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&pre))
            .await;
    if active_diseases.iter().any(|d| d == "gonorrhea") {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "🦠 Из-за болезни тебе отказано в бонусе.",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let lobby_type = fetch_active_lobby_type(state, chat_id, user_id, now).await;

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
    let _guard = lock.lock().await;

    let Ok(mut data) = state
        .user_mgr
        .get_user_data_locked(eff_cid, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    else {
        return;
    };

    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false)
        || (user_id != state.config.creator_id
            && now - data.get("last_bonus_time").and_then(|v| v.as_f64()).unwrap_or(0.0)
                < BONUS_COOLDOWN)
    {
        drop(_guard);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                "❌ Ты уже собирал доход недавно.",
            ))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    let bank_deposit = data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
    let custom_bank_id = parse_bank_name(data.get("bank_name"));
    let has_custom_bank = custom_bank_id.is_some();
    let is_daily = user_id == state.config.creator_id
        || (now - data.get("last_daily_time").and_then(|v| v.as_f64()).unwrap_or(0.0)
            >= DAILY_COOLDOWN);

    let bank_income = if is_daily && bank_deposit > 0 && !has_custom_bank {
        if bank_deposit <= 100_000_000 {
            (bank_deposit as f64 * 0.01) as i64
        } else if bank_deposit <= 1_000_000_000 {
            (bank_deposit as f64 * 0.005) as i64
        } else {
            (bank_deposit as f64 * 0.002) as i64
        }
    } else {
        0
    };

    let mut base_bonus = BASE_BONUS;
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let neg_lvl = data
        .get("skills")
        .and_then(|s| s.get("negotiation"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let pet_id = data
        .get("pet")
        .and_then(|p| p.get("id"))
        .and_then(|v| v.as_str());
    let mut tax_percent = calculate_progressive_tax(&state.cache, balance, base_tax, neg_lvl, pet_id);

    let mut biz_income = 0_i64;
    let mut car_income = 0_i64;
    let inv = data.get("inventory").and_then(|v| v.as_object());
    let biz_levels = data.get("biz_levels").and_then(|v| v.as_object());

    if let Some(inv_map) = inv {
        for (item_id, count_val) in inv_map {
            let count = count_val.as_i64().unwrap_or(0);
            if count <= 0 {
                continue;
            }
            if let Some(item) = find_item(item_id) {
                match item.action {
                    ItemAction::Business => {
                        let lvl = biz_levels
                            .and_then(|m| m.get(item_id))
                            .and_then(|v| v.as_i64())
                            .unwrap_or(1);
                        let mult = 1.0 + BIZ_LEVEL_BONUS * ((lvl - 1) as f64);
                        biz_income += ((item.income as f64 * mult) as i64) * count.min(BIZ_COUNT_CAP);
                    }
                    ItemAction::Car => {
                        car_income += item.income * count.min(BIZ_COUNT_CAP);
                    }
                    ItemAction::Other => {}
                }
            }
        }
    }

    if data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) {
        biz_income = (biz_income as f64 * 0.1) as i64;
        car_income = (car_income as f64 * 0.1) as i64;
    }

    if active_diseases.iter().any(|d| d == "candidiasis") {
        base_bonus /= 2;
    }
    if pet_id == Some("hamster") && !active_diseases.iter().any(|d| d == "hpv") {
        base_bonus += 500;
    }

    if lobby_type == "golden" {
        base_bonus = (base_bonus as f64 * 1.2) as i64;
        biz_income = (biz_income as f64 * 1.2) as i64;
        car_income = (car_income as f64 * 1.2) as i64;
    } else if lobby_type == "tax" {
        tax_percent = (tax_percent / 2).max(0);
    }

    let pperks = get_prestige_perks(&data);
    if pperks.level > 0 {
        tax_percent = (tax_percent - pperks.tax_discount).max(0);
    }

    let extra_income = biz_income.saturating_add(car_income).saturating_add(bank_income);
    let tax_amt = (extra_income as f64 * (tax_percent as f64 / 100.0)) as i64;

    let meme_bonuses = crate::handlers::cards_system::get_user_meme_bonuses(&data);
    let card_boost = (((base_bonus.saturating_add(extra_income)) as f64) * meme_bonuses.multiplier) as i64
        + meme_bonuses.flat;

    let mut luxury_tax = 0_i64;
    if is_daily && pperks.level < 6 {
        let threshold = get_tier(pperks.level + 1)
            .map(|t| t.cost)
            .unwrap_or(50_000_000);
        let total_wealth = balance.saturating_add(bank_deposit);
        if total_wealth > threshold {
            let excess = total_wealth - threshold;
            luxury_tax = (excess as f64 * 0.015) as i64;
            if pperks.level > 0 && pperks.tax_discount > 0 {
                luxury_tax = (luxury_tax as f64 * (1.0 - pperks.tax_discount as f64 / 100.0)) as i64;
            }
        }
    }

    let subtotal = base_bonus
        .saturating_add(extra_income)
        .saturating_sub(tax_amt)
        .saturating_add(card_boost);
    let prestige_boosted = (subtotal as f64 * pperks.income_multiplier) as i64;
    let prestige_bonus_amount = (prestige_boosted - subtotal).max(0);
    let mut total = prestige_boosted;

    let has_ark = inv
        .map(|m| {
            m.get("kovcheg").and_then(|v| v.as_i64()).unwrap_or(0) > 0
                || m.get("prestige_ark").and_then(|v| v.as_i64()).unwrap_or(0) > 0
        })
        .unwrap_or(false);
    if is_daily && has_ark {
        total = (total as f64 * 1.2) as i64;
    }

    let max_tax = (total - base_bonus).max(0).min((total as f64 * 0.25) as i64);
    let applied_luxury_tax = luxury_tax.min(max_tax);
    total = total.saturating_sub(applied_luxury_tax);

    // Note: bank_income is already included in extra_income -> balance; do not double-add to bank_deposit.
    data["balance"] = json!(balance.saturating_add(total));
    data["last_bonus_time"] = json!(now);
    if is_daily {
        data["last_daily_time"] = json!(now);
    }

    state.user_mgr.set_in_cache(eff_cid, user_id, data).await;
    state.user_mgr.mark_dirty(eff_cid, user_id);
    drop(_guard);
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

    // Credit custom bank tax AFTER dropping user_lock so bank_lock order is never inverted.
    if tax_amt > 0 {
        if let Some(bid) = custom_bank_id {
            let b_lock = state.get_bank_lock(eff_cid, bid);
            let _bg = b_lock.lock().await;
            let b_path = format!("chats/{eff_cid}/banks/{bid}");
            if let Ok(Some(b_doc)) = state.db.get_doc(&b_path).await {
                let cap = b_doc.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
                let mut m = serde_json::Map::new();
                m.insert("capital".into(), json!(cap.saturating_add(tax_amt)));
                crate::handlers::bank::create_or_update_bank(state, eff_cid, bid, m).await;
                crate::handlers::bank::invalidate_bank_cache(state, eff_cid, Some(bid), None);
            }
        }
    }

    let mut text = String::from("🧾 <b>Квитанция о доходах</b>\n\n");
    if base_bonus > 0 {
        text.push_str(&format!("🎁 Ежедневный бонус: <b>{base_bonus}</b>\n"));
    }
    text.push_str(&format!(
        "🏢 Доход с бизнесов: <b>{biz_income}</b>\n🚗 Доход с машин: <b>{car_income}</b>\n"
    ));
    if card_boost > 0 {
        text.push_str(&format!("🃏 Бонус от карточек: <b>+{card_boost}</b>\n"));
    }
    if prestige_bonus_amount > 0 {
        let p_pct = ((pperks.income_multiplier - 1.0) * 100.0).round() as i64;
        text.push_str(&format!(
            "🎖 Престиж [{}/6] {} (+{p_pct}%): <b>+{prestige_bonus_amount}</b>\n",
            pperks.level, pperks.badge
        ));
    }
    text.push_str(&format!("➖ Налог ({tax_percent}%): <b>-{tax_amt}</b>\n"));
    if applied_luxury_tax > 0 {
        text.push_str(&format!(
            "🏛 Налог на сверхкапитал: <b>-{applied_luxury_tax}</b>\n"
        ));
    }
    text.push_str(&format!(
        "-----------------------\n💰 Итого на руки: <b>{total}</b> сыроежек"
    ));

    if bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, &text))
        .await
        .is_err()
    {
        let _ = bot.send_html(chat_id, text).await;
    }
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

async fn process_collectors(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    data: &Value,
    base_earnings: i64,
    pet_id: Option<&str>,
    trigger_chance: i64,
) -> (i64, String, bool) {
    let debts = data.get("debts").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if debts.is_empty() && balance >= 0 {
        return (base_earnings, String::new(), false);
    }
    if pet_id == Some("dragon") {
        return (base_earnings, String::new(), true);
    }

    let (triggered, chosen_lender, penalty_roll) = {
        let mut rng = rand::thread_rng();
        let roll = rng.gen_range(1..=100);
        let keys: Vec<String> = debts.keys().cloned().collect();
        let chosen = keys.choose(&mut rng).cloned();
        let pen = rng.gen_range(100..=300);
        (roll <= trigger_chance, chosen, pen)
    };
    if !triggered {
        return (base_earnings, String::new(), false);
    }

    if let Some(lender_key) = chosen_lender {
        let debt_amt = debts.get(&lender_key).and_then(|v| v.as_i64()).unwrap_or(0);
        let cut = ((base_earnings as f64 * 0.5) as i64).max(1);
        let pay_amount = cut.min(debt_amt);
        if pay_amount <= 0 {
            return (base_earnings, String::new(), false);
        }
        let final_earnings = (base_earnings - pay_amount).max(0);
        let mut updated_debts = debts;
        let rem = debt_amt - pay_amount;
        if rem <= 0 {
            updated_debts.remove(&lender_key);
        } else {
            updated_debts.insert(lender_key.clone(), json!(rem));
        }
        let _ = state
            .user_mgr
            .update_user_field(chat_id, user_id, "debts", Value::Object(updated_debts))
            .await;

        let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
        if let Some(rest) = lender_key.strip_prefix("bank_") {
            let mut lender_name = "Банк".to_string();
            if let Some(banker_id) = rest.split('_').next().and_then(|s| s.parse::<i64>().ok()) {
                let b_lock = state.get_bank_lock(eff_cid, banker_id);
                let _bg = b_lock.lock().await;
                let b_path = format!("chats/{eff_cid}/banks/{banker_id}");
                if let Ok(Some(b_doc)) = state.db.get_doc(&b_path).await {
                    lender_name = b_doc
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Неизвестный Банк")
                        .to_string();
                    let cap = b_doc.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
                    let mut m = serde_json::Map::new();
                    m.insert("capital".into(), json!(cap.saturating_add(pay_amount)));
                    crate::handlers::bank::create_or_update_bank(state, eff_cid, banker_id, m).await;
                    crate::handlers::bank::invalidate_bank_cache(state, eff_cid, Some(banker_id), None);
                }
            }
            let msg = format!(
                "\n\n🦹‍♂️ <b>КОЛЛЕКТОРЫ БАНКА!</b> Забрали <b>{pay_amount}</b> сыр. в счёт долга для <b>{}</b>.",
                escape_html(&lender_name)
            );
            return (final_earnings, msg, false);
        } else if let Ok(lender_id) = lender_key.parse::<i64>() {
            let l_name = state
                .user_mgr
                .get_user_data(chat_id, lender_id, None, None)
                .await
                .ok()
                .and_then(|d| d.get("full_name").and_then(|v| v.as_str()).map(ToString::to_string))
                .unwrap_or_else(|| "Кредитор".to_string());
            let _ = state
                .user_mgr
                .update_user_balance(chat_id, lender_id, pay_amount, None)
                .await;
            let msg = format!(
                "\n\n🦹‍♂️ <b>ЧАСТНЫЕ КОЛЛЕКТОРЫ!</b> Забрали <b>{pay_amount}</b> сыр. в счёт долга для <b>{}</b>.",
                escape_html(&l_name)
            );
            return (final_earnings, msg, false);
        }
        return (final_earnings, String::new(), false);
    }

    let _ = state
        .user_mgr
        .update_user_balance(chat_id, user_id, -penalty_roll, Some(0))
        .await;
    let msg = format!(
        "\n\n🦹‍♂️ <b>КОЛЛЕКТОРЫ БАНКА!</b> Отобрали весь заработок и выбили ещё <b>{penalty_roll}</b> сыр. сверху."
    );
    (0, msg, false)
}

fn cleanup_expired_games(map: &dashmap::DashMap<String, PendingMiniGame>) {
    let now = now_secs();
    map.retain(|_, g| now <= g.expires_at);
}

pub async fn cmd_work(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);

    let now = now_secs();
    let data = {
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        let Ok(mut data) = state
            .user_mgr
            .get_user_data_locked(eff_cid, user_id, Some(&full_name), user.username.as_deref())
            .await
        else {
            return;
        };
        if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
            drop(_guard);
            let _ = bot.send_html(chat_id, "Ты в бане и не можешь работать.").await;
            return;
        }
        let last_work = data
            .get("last_work_time")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        if now - last_work < WORK_COOLDOWN {
            drop(_guard);
            let remain = (WORK_COOLDOWN - (now - last_work)) as i64;
            let mins = remain / 60;
            let secs = remain % 60;
            let _ = bot
                .send_html(chat_id, format!("⏳ Ты устал. Отдохни ещё {mins} мин. {secs} сек."))
                .await;
            return;
        }
        data["last_work_time"] = json!(now);
        state.user_mgr.set_in_cache(eff_cid, user_id, data.clone()).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        data
    };

    let sick =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data))
            .await;
    if sick.iter().any(|d| d == "hiv") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>ВИЧ</b>: У тебя нет сил работать. Зарплата обнулена.",
            )
            .await;
        return;
    }

    let is_banker = data
        .get("is_banker")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let (mut base_earnings, banker_contrib) = {
        let mut rng = rand::thread_rng();
        let raw = rng.gen_range(100..=700);
        let base = if is_banker { (raw as f64 * 0.8) as i64 } else { raw };
        let contrib = rng.gen_range(500..=2000);
        (base, contrib)
    };

    let mut bank_profit_msg = String::new();
    if is_banker {
        let b_lock = state.get_bank_lock(eff_cid, user_id);
        let _bg = b_lock.lock().await;
        let b_path = format!("chats/{eff_cid}/banks/{user_id}");
        if let Ok(Some(b_doc)) = state.db.get_doc(&b_path).await {
            let cap = b_doc.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
            let mut m = serde_json::Map::new();
            m.insert("capital".into(), json!(cap.saturating_add(banker_contrib)));
            crate::handlers::bank::create_or_update_bank(state, eff_cid, user_id, m).await;
            crate::handlers::bank::invalidate_bank_cache(state, eff_cid, Some(user_id), None);
            bank_profit_msg = format!(
                "\n🏢 Ваша деятельность принесла банку <b>+{banker_contrib}</b> сыр. в капитал!"
            );
        }
    }

    let mut pet_id = data
        .get("pet")
        .and_then(|p| p.get("id"))
        .and_then(|v| v.as_str());
    let mut pet_msg = String::new();
    if sick.iter().any(|d| d == "hpv") {
        pet_id = None;
        pet_msg = "\n🦠 <b>ВПЧ</b>: Питомец не подходит к тебе.".to_string();
    }
    if pet_id == Some("cat") {
        base_earnings = (base_earnings as f64 * 1.2) as i64;
        pet_msg = "\n🐱 Кот помог заработать на 20% больше!".to_string();
    }

    let (mut final_earnings, collector_msg, dragon_blocked) =
        process_collectors(state, chat_id, user_id, &data, base_earnings, pet_id, 30).await;
    let has_debts = data
        .get("debts")
        .and_then(|v| v.as_object())
        .is_some_and(|m| !m.is_empty());
    if dragon_blocked && (has_debts || data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) < 0)
    {
        pet_msg.push_str("\n🐉 Дракон отпугнул коллекторов!");
    }

    let lobby_type = fetch_active_lobby_type(state, chat_id, user_id, now).await;
    let mut lobby_msg = String::new();
    if lobby_type == "golden" {
        final_earnings = (final_earnings as f64 * 1.2) as i64;
        lobby_msg = "\n🌟 Золотой век: +20% к зарплате!".to_string();
    } else if lobby_type == "work" {
        final_earnings = (final_earnings as f64 * 1.4) as i64;
        lobby_msg = "\n🏭 Индустриализация: +40% к зарплате!".to_string();
    }

    let (final_earnings, season_msg) = apply_season_logic(
        &state.db,
        &state.cache,
        &state.user_mgr,
        chat_id,
        user_id,
        final_earnings,
    )
    .await;

    if final_earnings > 0 {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, final_earnings, None)
            .await;
    }
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

    let s_cfg = get_season_config(&state.db, &state.cache).await;
    let seasonal_jobs: Option<Vec<String>> = if s_cfg
        .get("active")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        s_cfg
            .get("strings")
            .and_then(|s| s.get("job_list"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(ToString::to_string))
                    .collect()
            })
    } else {
        None
    };

    let job = {
        let mut rng = rand::thread_rng();
        if let Some(list) = seasonal_jobs.filter(|l| !l.is_empty()) {
            list.choose(&mut rng).unwrap().clone()
        } else if is_banker {
            [
                "поработал с документами",
                "провёл встречу с инвесторами",
                "свёл дебет с кредитом",
                "продал акции банка",
            ]
            .choose(&mut rng)
            .unwrap()
            .to_string()
        } else {
            [
                "разгрузил вагоны",
                "написал код за еду",
                "доставил пиццу",
                "отработал смену на заводе",
                "собрал металлолом",
            ]
            .choose(&mut rng)
            .unwrap()
            .to_string()
        }
    };

    let raw_afk = format!(
        "💼 Ты <b>{job}</b> и заработал <b>{final_earnings}</b> сыроежек!{pet_msg}{lobby_msg}{collector_msg}{bank_profit_msg}{season_msg}"
    );
    let afk_text = get_glitch_text(&state.db, &state.cache, &raw_afk).await;

    let game_id = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
    let lobby_boost = match lobby_type.as_str() {
        "work" => 1.4,
        "golden" => 1.2,
        _ => 1.0,
    };

    let (bonus, game_text, markup) = {
        let mut rng = rand::thread_rng();
        let raw_b = if is_banker {
            rng.gen_range(500..=1250)
        } else {
            rng.gen_range(1000..=2500)
        };
        let bonus = (raw_b as f64 * lobby_boost) as i64;
        let mut builder = InlineKeyboardBuilder::new();

        let game_text = if is_banker {
            let a = rng.gen_range(100..=500);
            let b = rng.gen_range(100..=500);
            let correct = a + b;
            let mut options = vec![
                correct,
                correct + rng.gen_range(10..=50),
                correct - rng.gen_range(10..=50),
            ];
            options.shuffle(&mut rng);
            for opt in options {
                let flag = if opt == correct { "1" } else { "0" };
                builder = builder.button(opt.to_string(), format!("work_btn_{game_id}_{flag}"));
            }
            format!("\n\n🎮 <b>ПРЕМИЯ:</b> Сведите баланс! <b>{a} + {b} = ?</b>")
        } else {
            let fruits = ["🍏", "🍎", "🍐", "🍊", "🍋", "🍌", "🍉", "🍇", "🍓", "🫐"];
            let target = *fruits.choose(&mut rng).unwrap();
            let mut options: Vec<&str> = fruits.choose_multiple(&mut rng, 3).copied().collect();
            if !options.contains(&target) {
                options[0] = target;
            }
            options.shuffle(&mut rng);
            for opt in options {
                let flag = if opt == target { "1" } else { "0" };
                builder = builder.button(opt, format!("work_btn_{game_id}_{flag}"));
            }
            format!("\n\n🎮 <b>ПРЕМИЯ:</b> Собери нужный товар! Нажми на <b>{target}</b>")
        };

        (bonus, game_text, builder.adjust(3).as_markup())
    };

    cleanup_expired_games(&state.active_work_games);
    state.active_work_games.insert(
        game_id,
        PendingMiniGame {
            user_id,
            bonus,
            expires_at: now_secs() + GAME_TTL,
        },
    );

    let _ = bot
        .send_message(
            SendMessageParams::new(chat_id, format!("{afk_text}{game_text}")).markup(Some(markup)),
        )
        .await;
}

pub async fn cb_work_btn(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split('_').collect();
    if parts.len() < 4 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let game_id = parts[2];
    let is_correct = parts[3] == "1";

    let Some(entry) = state.active_work_games.get(game_id) else {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("⏳ Время вышло или игра уже завершена!"),
                true,
            )
            .await;
        return;
    };
    let owner_id = entry.user_id;
    let expires_at = entry.expires_at;
    drop(entry);

    if owner_id != cb.from.id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Это не твоя работа!"), true)
            .await;
        return;
    }

    let Some(msg) = &cb.message else { return };
    if now_secs() > expires_at {
        state.active_work_games.remove(game_id);
        let _ = bot
            .edit_message_reply_markup(EditMessageReplyMarkupParams {
                chat_id: msg.chat.id,
                message_id: msg.message_id,
                reply_markup: None,
            })
            .await;
        let _ = bot
            .answer_callback_query(&cb.id, Some("⏳ Время вышло!"), true)
            .await;
        return;
    }

    let Some((_, game)) = state.active_work_games.remove(game_id) else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };

    let original = msg.content_text();
    let chat_id = msg.chat.id;
    let new_text = if is_correct {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, cb.from.id, game.bonus, None)
            .await;
        format!("{original}\n\n✅ <b>Успех!</b> Премия <b>{}</b> сыр.!", game.bonus)
    } else {
        format!("{original}\n\n❌ <b>Ошибка!</b> Премия сгорела.")
    };

    if bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, &new_text))
        .await
        .is_err()
    {
        let _ = bot.send_html(chat_id, new_text).await;
    }
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cmd_crime(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let now = now_secs();
    let data = {
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        let Ok(mut data) = state
            .user_mgr
            .get_user_data_locked(eff_cid, user_id, Some(&full_name), user.username.as_deref())
            .await
        else {
            return;
        };
        if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
            drop(_guard);
            let _ = bot
                .send_html(chat_id, "Ты в бане и не можешь совершать преступления.")
                .await;
            return;
        }

        let last_crime = data
            .get("last_crime_time")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        if now - last_crime < CRIME_COOLDOWN {
            drop(_guard);
            let remain = (CRIME_COOLDOWN - (now - last_crime)) as i64;
            let mins = remain / 60;
            let secs = remain % 60;
            let _ = bot
                .send_html(
                    chat_id,
                    format!("⏳ Копы ищут тебя. Заляг на дно ещё {mins} мин. {secs} сек."),
                )
                .await;
            return;
        }
        data["last_crime_time"] = json!(now);
        state.user_mgr.set_in_cache(eff_cid, user_id, data.clone()).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        data
    };

    let sick =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data))
            .await;

    let stealth_level = data
        .get("skills")
        .and_then(|s| s.get("stealth"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let mut success_chance = 0.5 + (stealth_level.min(20) as f64) * 0.02;

    let mut pet_id = data
        .get("pet")
        .and_then(|p| p.get("id"))
        .and_then(|v| v.as_str());
    let mut pet_msg = String::new();
    if sick.iter().any(|d| d == "hpv") {
        pet_id = None;
        pet_msg = "\n🦠 <b>ВПЧ</b>: Питомец отказался помогать.".to_string();
    }
    if pet_id == Some("dragon") {
        success_chance += 0.10;
        pet_msg = "\n🐉 Дракон помогает провернуть дело!".to_string();
    }

    let lobby_type = fetch_active_lobby_type(state, chat_id, user_id, now).await;
    if lobby_type == "crime" {
        success_chance += 0.20;
    }
    if sick.iter().any(|d| d == "syphilis") {
        success_chance /= 2.0;
        pet_msg.push_str("\n🦠 <b>Сифилис</b>: шанс успеха урезан вдвое.");
    }
    success_chance = success_chance.clamp(0.05, 0.95);

    let is_banker = data
        .get("is_banker")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let (failed, fine_raw, base_raw, contrib_raw) = {
        let mut rng = rand::thread_rng();
        let roll = rng.gen::<f64>();
        let fine = rng.gen_range(500..=1500);
        let raw_earn = rng.gen_range(200..=500);
        let contrib = rng.gen_range(500..=1500);
        (roll >= success_chance, fine, raw_earn, contrib)
    };

    if failed {
        let (fine, msg) = if lobby_type == "crime" {
            let f = ((fine_raw as f64 * 0.2) as i64).max(1);
            (
                f,
                format!("🚔 Тебя почти поймали, но благодаря <b>Амнистии</b> ты отделался штрафом: <b>{f}</b> сыр."),
            )
        } else {
            (
                fine_raw,
                format!("🚔 Тебя поймали! Суд выписал штраф в <b>{fine_raw}</b> сыр."),
            )
        };
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, -fine, Some(0))
            .await;
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
        let _ = bot.send_html(chat_id, msg).await;
        return;
    }

    let base_earnings = if is_banker {
        (base_raw as f64 * 0.8) as i64
    } else {
        base_raw
    };

    let mut bank_profit_msg = String::new();
    if is_banker {
        let b_lock = state.get_bank_lock(eff_cid, user_id);
        let _bg = b_lock.lock().await;
        let b_path = format!("chats/{eff_cid}/banks/{user_id}");
        if let Ok(Some(b_doc)) = state.db.get_doc(&b_path).await {
            let cap = b_doc.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
            let mut m = serde_json::Map::new();
            m.insert("capital".into(), json!(cap.saturating_add(contrib_raw)));
            crate::handlers::bank::create_or_update_bank(state, eff_cid, user_id, m).await;
            crate::handlers::bank::invalidate_bank_cache(state, eff_cid, Some(user_id), None);
            bank_profit_msg = format!(
                "\n🏢 Часть теневой добычи (<b>+{contrib_raw}</b> сыр.) отмыта и зачислена в капитал вашего банка!"
            );
        }
    }

    let (mut final_earnings, collector_msg, dragon_blocked) =
        process_collectors(state, chat_id, user_id, &data, base_earnings, pet_id, 40).await;
    let has_debts = data
        .get("debts")
        .and_then(|v| v.as_object())
        .is_some_and(|m| !m.is_empty());
    if dragon_blocked && (has_debts || data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) < 0)
    {
        pet_msg.push_str(" И отпугнул коллекторов!");
    }

    let mut lobby_msg = String::new();
    if lobby_type == "golden" {
        final_earnings = (final_earnings as f64 * 1.2) as i64;
        lobby_msg = "\n🌟 Золотой век: +20% к кушу!".to_string();
    } else if lobby_type == "crime" {
        final_earnings = (final_earnings as f64 * 1.2) as i64;
        lobby_msg = "\n🥷 Амнистия: куш увеличен!".to_string();
    }

    let (final_earnings, season_msg) = apply_season_logic(
        &state.db,
        &state.cache,
        &state.user_mgr,
        chat_id,
        user_id,
        final_earnings,
    )
    .await;

    if final_earnings > 0 {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, final_earnings, None)
            .await;
    }
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

    let raw_afk = format!(
        "🥷 <b>Успешное проникновение!</b> Ты нашёл <b>{final_earnings}</b> сыр.{pet_msg}{lobby_msg}{collector_msg}{bank_profit_msg}{season_msg}"
    );
    let afk_text = get_glitch_text(&state.db, &state.cache, &raw_afk).await;

    let game_id = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
    let lobby_boost = if matches!(lobby_type.as_str(), "golden" | "crime") {
        1.2
    } else {
        1.0
    };

    let (bonus, target, markup) = {
        let mut rng = rand::thread_rng();
        let bonus = (rng.gen_range(1500..=4000) as f64 * lobby_boost) as i64;
        let tools = ["🔧", "🪛", "🔑", "🔨", "🪚", "🧲"];
        let targets = ["🔑", "🧲", "🪛"];
        let target = *targets.choose(&mut rng).unwrap();
        let mut options: Vec<&str> = tools.choose_multiple(&mut rng, 3).copied().collect();
        if !options.contains(&target) {
            options[0] = target;
        }
        options.shuffle(&mut rng);

        let mut builder = InlineKeyboardBuilder::new();
        for opt in options {
            let flag = if opt == target { "1" } else { "0" };
            builder = builder.button(opt, format!("crime_btn_{game_id}_{flag}"));
        }
        (bonus, target, builder.adjust(3).as_markup())
    };

    let game_text = format!(
        "\n\n🔒 <b>ВЗЛОМ СЕЙФА:</b> Выбери правильный инструмент (<b>{target}</b>)!"
    );
    cleanup_expired_games(&state.active_crime_games);
    state.active_crime_games.insert(
        game_id,
        PendingMiniGame {
            user_id,
            bonus,
            expires_at: now_secs() + GAME_TTL,
        },
    );

    let _ = bot
        .send_message(
            SendMessageParams::new(chat_id, format!("{afk_text}{game_text}")).markup(Some(markup)),
        )
        .await;
}

pub async fn cb_crime_btn(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data_str.split('_').collect();
    if parts.len() < 4 {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    let game_id = parts[2];
    let is_correct = parts[3] == "1";

    let Some(entry) = state.active_crime_games.get(game_id) else {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("⏳ Слишком поздно! Сейф заблокировался."),
                true,
            )
            .await;
        return;
    };
    let owner_id = entry.user_id;
    let expires_at = entry.expires_at;
    drop(entry);

    if owner_id != cb.from.id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Это не твой сейф!"), true)
            .await;
        return;
    }

    let Some(msg) = &cb.message else { return };
    if now_secs() > expires_at {
        state.active_crime_games.remove(game_id);
        let _ = bot
            .edit_message_reply_markup(EditMessageReplyMarkupParams {
                chat_id: msg.chat.id,
                message_id: msg.message_id,
                reply_markup: None,
            })
            .await;
        let _ = bot
            .answer_callback_query(&cb.id, Some("⏳ Время вышло, копы уже здесь!"), true)
            .await;
        return;
    }

    let Some((_, game)) = state.active_crime_games.remove(game_id) else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };

    let original = msg.content_text();
    let chat_id = msg.chat.id;
    let new_text = if is_correct {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, cb.from.id, game.bonus, None)
            .await;
        format!(
            "{original}\n\n💎 <b>ДЖЕКПОТ!</b> Ты вытащил <b>{}</b> сыр.!",
            game.bonus
        )
    } else {
        let penalty = rand::thread_rng().gen_range(500..=1500);
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, cb.from.id, -penalty, Some(0))
            .await;
        format!("{original}\n\n🚨 <b>ПРОВАЛ!</b> Сирена! Ты потерял <b>{penalty}</b> сыр.")
    };

    if bot
        .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, &new_text))
        .await
        .is_err()
    {
        let _ = bot.send_html(chat_id, new_text).await;
    }
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cmd_rob_bank(state: &AppState, bot: &BotClient, message: &Message) {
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
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot
            .send_html(chat_id, "Ты в бане и не можешь грабить банки.")
            .await;
        return;
    }
    if data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) {
        let _ = bot
            .send_html(chat_id, "🏦 Банкирам запрещено грабить коллег!")
            .await;
        return;
    }

    let text = message.content_text();
    let parts: Vec<&str> = text.splitn(3, char::is_whitespace).collect();
    if parts.len() < 3 || parts[2].trim().is_empty() {
        let _ = bot
            .send_html(chat_id, "Использование: <code>ограбить банк [Название]</code>")
            .await;
        return;
    }
    let identifier = parts[2].trim();

    let last_rob = data
        .get("last_bank_rob_time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let now = now_secs();
    if now - last_rob < ROB_BANK_COOLDOWN {
        let rem = (ROB_BANK_COOLDOWN - (now - last_rob)) as i64;
        let hours = rem / 3600;
        let mins = (rem % 3600) / 60;
        let _ = bot
            .send_html(
                chat_id,
                format!("⏳ Полиция патрулирует. Заляг на дно ещё на {hours} ч. {mins} мин."),
            )
            .await;
        return;
    }

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let banks = state
        .db
        .list_collection(&format!("chats/{eff_cid}/banks"))
        .await
        .unwrap_or_default();
    let found = banks.into_iter().find(|(doc_id, b)| {
        let b_name = b.get("name").and_then(|v| v.as_str()).unwrap_or("");
        doc_id.eq_ignore_ascii_case(identifier)
            || b_name.to_lowercase().contains(&identifier.to_lowercase())
    });

    let Some((bank_doc_id, _)) = found else {
        let _ = bot
            .send_html(chat_id, "🏦 Банк не найден. Проверь название.")
            .await;
        return;
    };

    let Ok(banker_key_id) = bank_doc_id.parse::<i64>() else {
        let _ = bot
            .send_html(chat_id, "🏦 Банк не найден. Проверь название.")
            .await;
        return;
    };
    if banker_key_id == user_id {
        let _ = bot
            .send_html(chat_id, "🏦 Ты не можешь грабить собственный банк!")
            .await;
        return;
    }

    // Lock bank BEFORE user to serialize cooldown + immunity + capital updates safely
    let b_lock = state.get_bank_lock(eff_cid, banker_key_id);
    let _bg = b_lock.lock().await;
    let b_path = format!("chats/{eff_cid}/banks/{bank_doc_id}");
    let Ok(Some(bank_data)) = state.db.get_doc(&b_path).await else {
        drop(_bg);
        let _ = bot
            .send_html(chat_id, "🏦 Банк не найден. Проверь название.")
            .await;
        return;
    };

    let target_banker_id = bank_data.get("banker_id").and_then(|v| v.as_i64()).unwrap_or(banker_key_id);
    let bank_name = escape_html(
        bank_data
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(identifier),
    );
    if target_banker_id == user_id {
        drop(_bg);
        let _ = bot
            .send_html(chat_id, "🏦 Ты не можешь грабить собственный банк!")
            .await;
        return;
    }

    let capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    if capital < 100_000 {
        drop(_bg);
        let _ = bot
            .send_html(chat_id, "🏦 В этом банке слишком мало денег, грабить нечего!")
            .await;
        return;
    }

    let last_robbed = bank_data
        .get("last_robbed_time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if now - last_robbed < BANK_ROB_IMMUNITY_TIME {
        drop(_bg);
        let rem = (BANK_ROB_IMMUNITY_TIME - (now - last_robbed)) as i64;
        let b_h = rem / 3600;
        let b_m = (rem % 3600) / 60;
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "🚨 <b>СИСТЕМА БЕЗОПАСНОСТИ АКТИВИРОВАНА!</b>\n\nБанк <b>{bank_name}</b> находится под усиленной охраной полиции после недавней тревоги.\nВсе хранилища заблокированы ещё на <b>{b_h} ч. {b_m} мин.</b>"
                ),
            )
            .await;
        return;
    }

    let u_lock = state.user_mgr.get_user_lock(eff_cid, user_id);
    let _ug = u_lock.lock().await;
    let Ok(mut fresh_u) = state
        .user_mgr
        .get_user_data_locked(eff_cid, user_id, Some(&full_name), user.username.as_deref())
        .await
    else {
        return;
    };
    if fresh_u.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }
    let fresh_last_rob = fresh_u
        .get("last_bank_rob_time")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if now - fresh_last_rob < ROB_BANK_COOLDOWN {
        drop(_ug);
        drop(_bg);
        let rem = (ROB_BANK_COOLDOWN - (now - fresh_last_rob)) as i64;
        let hours = rem / 3600;
        let mins = (rem % 3600) / 60;
        let _ = bot
            .send_html(
                chat_id,
                format!("⏳ Полиция патрулирует. Заляг на дно ещё на {hours} ч. {mins} мин."),
            )
            .await;
        return;
    }
    fresh_u["last_bank_rob_time"] = json!(now);
    state.user_mgr.set_in_cache(eff_cid, user_id, fresh_u.clone()).await;
    state.user_mgr.mark_dirty(eff_cid, user_id);
    drop(_ug);

    let stealth_level = fresh_u
        .get("skills")
        .and_then(|s| s.get("stealth"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .min(10);
    let sec_level = bank_data
        .get("upgrade_security")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    let success_chance =
        (0.01 + (stealth_level as f64) * 0.002 - (sec_level as f64) * 0.003).clamp(0.002, 0.03);
    let chance_percent = (success_chance * 10000.0).round() / 100.0;

    let (won, steal_pct) = {
        let mut rng = rand::thread_rng();
        (rng.gen::<f64>() < success_chance, rng.gen_range(0.001..=0.005))
    };

    if won {
        let raw_stolen = (capital as f64 * steal_pct) as i64;
        let stolen = raw_stolen
            .clamp(MIN_BANK_ROB_LOOT, MAX_BANK_ROB_LOOT)
            .min((capital / 2).max(1));
        let mut m = serde_json::Map::new();
        m.insert("last_robbed_time".into(), json!(now));
        m.insert("capital".into(), json!((capital - stolen).max(0)));
        crate::handlers::bank::create_or_update_bank(state, eff_cid, banker_key_id, m).await;
        crate::handlers::bank::invalidate_bank_cache(state, eff_cid, Some(banker_key_id), None);
        drop(_bg);

        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, stolen, None)
            .await;
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
        let formatted_stolen = format_spaces(stolen);
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "🥷 <b>НЕВЕРОЯТНОЕ ОГРАБЛЕНИЕ ВЕКА!</b>\n\nВам чудом удалось взломать защитные протоколы банка <b>{bank_name}</b> (шанс был всего {chance_percent}%!) и скрыться до приезда спецназа.\n\n💰 Вы вынесли из хранилища: <b>{formatted_stolen}</b> сыроежек!\n🚨 Банк переведён в режим максимальной тревоги на 4 часа."
                ),
            )
            .await;
        if target_banker_id != 0 {
            let _ = bot
                .send_html(
                    target_banker_id,
                    format!(
                        "🚨 <b>ТРЕВОГА В ВАШЕМ БАНКЕ!</b>\n\nБанк <b>{bank_name}</b> был ограблен неизвестными!\n💸 Ущерб хранилища: <b>-{formatted_stolen}</b> сыроежек.\n🛡️ Рекомендуется прокачать охрану сейфа: <code>/bank_upgrades</code>"
                    ),
                )
                .await;
        }
    } else {
        let mut m = serde_json::Map::new();
        m.insert("last_robbed_time".into(), json!(now));
        crate::handlers::bank::create_or_update_bank(state, eff_cid, banker_key_id, m).await;
        crate::handlers::bank::invalidate_bank_cache(state, eff_cid, Some(banker_key_id), None);
        drop(_bg);

        let user_balance = fresh_u.get("balance").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
        let penalty = ((user_balance as f64 * 0.10) as i64).clamp(500_000, 5_000_000);
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, -penalty, Some(0))
            .await;
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
        let sec_guard_msg = if sec_level > 0 {
            format!(" (Охрана {sec_level} ур. нейтрализовала налёт)")
        } else {
            String::new()
        };
        let until_ts = (now as i64) + 1800;
        let mute_text = match bot
            .restrict_chat_member(
                chat_id,
                user_id,
                ChatPermissions {
                    can_send_messages: Some(false),
                    ..Default::default()
                },
                Some(until_ts),
            )
            .await
        {
            Ok(_) => "\n👮 Вы арестованы и отправлены в тюрьму (мут) на 30 минут!",
            Err(_) => "\n🏃 Вам удалось вырваться и сбежать, но сумку с деньгами бросили.",
        };
        let formatted_penalty = format_spaces(penalty);
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "🚔 <b>ОБЛАВА И ПРОВАЛ ОГРАБЛЕНИЯ!</b>{sec_guard_msg}\n\nСигнализация банка <b>{bank_name}</b> сработала мгновенно! Системы сейфа заблокировали двери, а вас окружила вооружённая охрана.\n\n💸 Штраф и конфискация: <b>-{formatted_penalty}</b> сыр.{mute_text}"
                ),
            )
            .await;
    }
}
