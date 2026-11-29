use std::collections::HashMap;
use std::f64::consts::PI;
use std::time::Duration;

use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, InlineKeyboardButton,
    InlineKeyboardMarkup, Message, SendMessageParams,
};
use rand::distributions::{Distribution, WeightedIndex};
use rand::seq::SliceRandom;
use rand::Rng;
use serde_json::json;

use crate::diseases::remove_disease;
use crate::seasons::get_season_config;
use crate::shop_catalog::find_item;
use crate::state::AppState;
use crate::utils::format_spaces;

pub struct BanyaDictorSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub rarity: &'static str,
    pub color: &'static str,
    pub weight: f64,
}

pub const BANYA_CASE_PRICE: i64 = 12_000;
pub const COZY_CASE_PRICE: i64 = 10_000;
pub const VHS_CASE_PRICE: i64 = 20_000;
pub const NY_CASE_PRICE: i64 = 20_000;

pub const BANYA_DICTORS_LIST: &[BanyaDictorSpec] = &[
    BanyaDictorSpec { id: "dictor_common", name: "обычный диктор тайний баний", rarity: "Обычный", color: "⚪", weight: 45.0 },
    BanyaDictorSpec { id: "dictor_simple", name: "простой диктор тайний баний", rarity: "Простой", color: "⚪", weight: 25.0 },
    BanyaDictorSpec { id: "dictor_basic", name: "базовый диктор тайний баний", rarity: "Базовый", color: "⚪", weight: 15.0 },
    BanyaDictorSpec { id: "dictor_uncommon", name: "необычный диктор тайний баний", rarity: "Необычный", color: "🟢", weight: 6.0 },
    BanyaDictorSpec { id: "dictor_rare", name: "редкий диктор тайний баний", rarity: "Редкий", color: "🔵", weight: 4.0 },
    BanyaDictorSpec { id: "dictor_epic", name: "эпический диктор тайний баний", rarity: "Эпический", color: "🟣", weight: 2.0 },
    BanyaDictorSpec { id: "dictor_legendary", name: "легендарный диктор тайний баний", rarity: "Легендарный", color: "🟡", weight: 1.5 },
    BanyaDictorSpec { id: "dictor_mythic", name: "мифический диктор тайний баний", rarity: "Мифический", color: "🔴", weight: 0.8 },
    BanyaDictorSpec { id: "dictor_cosmic", name: "космический диктор тайний баний", rarity: "Космический", color: "🌌", weight: 0.4 },
    BanyaDictorSpec { id: "dictor_divine", name: "божественный диктор тайний баний", rarity: "Божественный", color: "⚡", weight: 0.1 },
    BanyaDictorSpec { id: "dictor_shadow", name: "теневой диктор тайний баний", rarity: "Теневой", color: "👤", weight: 0.03 },
    BanyaDictorSpec { id: "dictor_abyss", name: "диктор бездны тайний баний", rarity: "Бездны", color: "🕳", weight: 0.03 },
    BanyaDictorSpec { id: "dictor_elder", name: "древний диктор тайний баний", rarity: "Древний", color: "⏳", weight: 0.03 },
    BanyaDictorSpec { id: "dictor_chaos", name: "диктор хаоса тайний баний", rarity: "Хаоса", color: "🌀", weight: 0.02 },
    BanyaDictorSpec { id: "dictor_void", name: "диктор пустоты тайний баний", rarity: "Пустоты", color: "🌌", weight: 0.02 },
    BanyaDictorSpec { id: "dictor_infinity", name: "бесконечный диктор тайний баний", rarity: "Бесконечный", color: "♾", weight: 0.02 },
    BanyaDictorSpec { id: "dictor_secret", name: "секретный диктор тайний баний", rarity: "Секретный", color: "🤫", weight: 0.02 },
    BanyaDictorSpec { id: "dictor_emperor", name: "императорский диктор тайний баний", rarity: "Императорский", color: "👑", weight: 0.01 },
    BanyaDictorSpec { id: "dictor_ghost", name: "призрачный диктор тайний баний", rarity: "Призрачный", color: "👻", weight: 0.01 },
    BanyaDictorSpec { id: "dictor_immortal", name: "бессмертный диктор тайний баний", rarity: "Бессмертный", color: "🪐", weight: 0.01 },
    BanyaDictorSpec { id: "dictor_celestial", name: "небесный диктор тайний баний", rarity: "Небесный", color: "✨", weight: 0.3 },
    BanyaDictorSpec { id: "dictor_astral", name: "астральный диктор тайний баний", rarity: "Астральный", color: "🌟", weight: 0.28 },
    BanyaDictorSpec { id: "dictor_quantum", name: "квантовый диктор тайний баний", rarity: "Квантовый", color: "⚛️", weight: 0.26 },
    BanyaDictorSpec { id: "dictor_singularity", name: "сингулярный диктор тайний баний", rarity: "Сингулярный", color: "🌌", weight: 0.24 },
    BanyaDictorSpec { id: "dictor_supernova", name: "сверхновый диктор тайний баний", rarity: "Сверхновый", color: "💥", weight: 0.22 },
    BanyaDictorSpec { id: "dictor_nebula", name: "туманный диктор тайний баний", rarity: "Туманный", color: "🌫", weight: 0.20 },
    BanyaDictorSpec { id: "dictor_hyperion", name: "гиперионский диктор тайний баний", rarity: "Гиперионский", color: "☀️", weight: 0.18 },
    BanyaDictorSpec { id: "dictor_chronos", name: "хронос-диктор тайний баний", rarity: "Хронос", color: "⌛️", weight: 0.16 },
    BanyaDictorSpec { id: "dictor_aether", name: "эфирный диктор тайний баний", rarity: "Эфирный", color: "✨", weight: 0.15 },
    BanyaDictorSpec { id: "dictor_primordial", name: "первозданный диктор тайний баний", rarity: "Первозданный", color: "🌋", weight: 0.14 },
    BanyaDictorSpec { id: "dictor_supreme", name: "верховный диктор тайний баний", rarity: "Верховный", color: "🔱", weight: 0.13 },
    BanyaDictorSpec { id: "dictor_archon", name: "архонтский диктор тайний баний", rarity: "Архонтский", color: "🛡", weight: 0.12 },
    BanyaDictorSpec { id: "dictor_seraph", name: "серафимский диктор тайний баний", rarity: "Серафимский", color: "👼", weight: 0.11 },
    BanyaDictorSpec { id: "dictor_leviathan", name: "левиафанский диктор тайний баний", rarity: "Левиафанский", color: "🐋", weight: 0.10 },
    BanyaDictorSpec { id: "dictor_phoenix", name: "феникс-диктор тайний баний", rarity: "Феникс", color: "🔥", weight: 0.09 },
    BanyaDictorSpec { id: "dictor_titan", name: "титанический диктор тайний баний", rarity: "Титанический", color: "🗿", weight: 0.08 },
    BanyaDictorSpec { id: "dictor_valkyrie", name: "валькирийский диктор тайний баний", rarity: "Валькирийский", color: "⚔️", weight: 0.075 },
    BanyaDictorSpec { id: "dictor_overlord", name: "владыка-диктор тайний баний", rarity: "Владыка", color: "👑", weight: 0.07 },
    BanyaDictorSpec { id: "dictor_omega", name: "омега-диктор тайний баний", rarity: "Омега", color: "Ω", weight: 0.065 },
    BanyaDictorSpec { id: "dictor_alpha", name: "альфа-диктор тайний баний", rarity: "Альфа", color: "Α", weight: 0.06 },
    BanyaDictorSpec { id: "dictor_multiverse", name: "мультивселенский диктор тайний баний", rarity: "Мультивселенский", color: "🌌", weight: 0.055 },
    BanyaDictorSpec { id: "dictor_transcendent", name: "трансцендентный диктор тайний баний", rarity: "Трансцендентный", color: "✨", weight: 0.05 },
    BanyaDictorSpec { id: "dictor_omnipotent", name: "всемогущий диктор тайний баний", rarity: "Всемогущий", color: "⚜️", weight: 0.045 },
    BanyaDictorSpec { id: "dictor_absolute", name: "абсолютный диктор тайний баний", rarity: "Абсолютный", color: "💎", weight: 0.04 },
    BanyaDictorSpec { id: "dictor_infinity_plus", name: "сверхбесконечный диктор тайний баний", rarity: "Сверхбесконечный", color: "♾✨", weight: 0.038 },
    BanyaDictorSpec { id: "dictor_dark_matter", name: "тёмноматериальный диктор тайний баний", rarity: "Тёмноматериальный", color: "🖤", weight: 0.036 },
    BanyaDictorSpec { id: "dictor_dark_energy", name: "тёмноэнергетический диктор тайний баний", rarity: "Тёмноэнергетический", color: "⚡️", weight: 0.034 },
    BanyaDictorSpec { id: "dictor_antimatter", name: "антиматериальный диктор тайний баний", rarity: "Антиматериальный", color: "💥", weight: 0.032 },
    BanyaDictorSpec { id: "dictor_hyperdimensional", name: "гиперпространственный диктор тайний баний", rarity: "Гиперпространственный", color: "🌀", weight: 0.03 },
    BanyaDictorSpec { id: "dictor_zenith", name: "зенитный диктор тайний баний", rarity: "Зенитный", color: "☀️", weight: 0.028 },
    BanyaDictorSpec { id: "dictor_apex", name: "апекс-диктор тайний баний", rarity: "Апекс", color: "🏆", weight: 0.026 },
    BanyaDictorSpec { id: "dictor_genesis", name: "генезис-диктор тайний баний", rarity: "Генезис", color: "🌱", weight: 0.024 },
    BanyaDictorSpec { id: "dictor_apocalypse", name: "апокалиптический диктор тайний баний", rarity: "Апокалиптический", color: "🌋", weight: 0.022 },
    BanyaDictorSpec { id: "dictor_ragnarok", name: "рагнарёк-диктор тайний баний", rarity: "Рагнарёк", color: "⚡️", weight: 0.020 },
    BanyaDictorSpec { id: "dictor_valhalla", name: "вальхалла-диктор тайний баний", rarity: "Вальхалла", color: "🛡", weight: 0.018 },
    BanyaDictorSpec { id: "dictor_olympus", name: "олимпский диктор тайний баний", rarity: "Олимпский", color: "🏛", weight: 0.016 },
    BanyaDictorSpec { id: "dictor_asgard", name: "асгардский диктор тайний баний", rarity: "Асгардский", color: "🔨", weight: 0.014 },
    BanyaDictorSpec { id: "dictor_eldritch", name: "иномировой диктор тайний баний", rarity: "Иномировой", color: "👁", weight: 0.012 },
    BanyaDictorSpec { id: "dictor_cthulhu", name: "ктулхический диктор тайний баний", rarity: "Ктулхический", color: "🐙", weight: 0.010 },
    BanyaDictorSpec { id: "dictor_solaris", name: "солярис-диктор тайний баний", rarity: "Солярис", color: "☀️", weight: 0.009 },
    BanyaDictorSpec { id: "dictor_lunar", name: "лунный диктор тайний баний", rarity: "Лунный", color: "🌙", weight: 0.008 },
    BanyaDictorSpec { id: "dictor_eclipse", name: "затменный диктор тайний баний", rarity: "Затменный", color: "🌒", weight: 0.007 },
    BanyaDictorSpec { id: "dictor_supernatural", name: "сверхестественный диктор тайний баний", rarity: "Сверхестественный", color: "🔮", weight: 0.006 },
    BanyaDictorSpec { id: "dictor_boundless", name: "безграничный диктор тайний баний", rarity: "Безграничный", color: "♾", weight: 0.005 },
    BanyaDictorSpec { id: "dictor_eternity", name: "вечность-диктор тайний баний", rarity: "Вечность", color: "⏳", weight: 0.004 },
    BanyaDictorSpec { id: "dictor_creation", name: "созидательный диктор тайний баний", rarity: "Созидательный", color: "🌍", weight: 0.003 },
    BanyaDictorSpec { id: "dictor_destruction", name: "разрушительный диктор тайний баний", rarity: "Разрушительный", color: "💥", weight: 0.002 },
    BanyaDictorSpec { id: "dictor_sovereign", name: "суверенный диктор тайний баний", rarity: "Суверенный", color: "👑", weight: 0.0015 },
    BanyaDictorSpec { id: "dictor_godlike", name: "богоподобный диктор тайний баний", rarity: "Богоподобный", color: "⚡️", weight: 0.0010 },
    BanyaDictorSpec { id: "dictor_antigravity", name: "антигравитационный диктор тайний баний", rarity: "Антигравитационный", color: "🚀", weight: 0.0005 },
];

pub fn allocate_batch_drops(count: i64, pool: &[(&str, f64)]) -> HashMap<String, i64> {
    let mut won = HashMap::new();
    if count <= 0 || pool.is_empty() {
        return won;
    }
    let weights: Vec<f64> = pool.iter().map(|(_, w)| (*w).max(1e-9)).collect();
    let mut rng = rand::thread_rng();

    if count <= 500 {
        let dist = WeightedIndex::new(&weights).unwrap();
        for _ in 0..count {
            let idx = dist.sample(&mut rng);
            let id = pool[idx].0.to_string();
            *won.entry(id).or_insert(0) += 1;
        }
        return won;
    }

    let total_w: f64 = weights.iter().sum();
    let probs: Vec<f64> = weights.iter().map(|w| w / total_w).collect();
    let mut raw_counts = Vec::with_capacity(pool.len());

    for &p in &probs {
        let mean = (count as f64) * p;
        let std_dev = ((count as f64) * p * (1.0 - p)).max(0.0).sqrt();
        let sample = if std_dev > 0.0 {
            let u1: f64 = rng.gen::<f64>().max(1e-12);
            let u2: f64 = rng.gen();
            let z = (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos();
            (mean + std_dev * z).round() as i64
        } else {
            mean.round() as i64
        };
        raw_counts.push(sample.clamp(0, count));
    }

    let sum_raw: i64 = raw_counts.iter().sum();
    let diff = count - sum_raw;
    if diff > 0 {
        let dist = WeightedIndex::new(&probs).unwrap();
        for _ in 0..diff {
            let idx = dist.sample(&mut rng);
            raw_counts[idx] += 1;
        }
    } else if diff < 0 {
        for _ in 0..(-diff) {
            let valid: Vec<usize> = raw_counts
                .iter()
                .enumerate()
                .filter_map(|(i, c)| (*c > 0).then_some(i))
                .collect();
            if valid.is_empty() {
                break;
            }
            let valid_w: Vec<f64> = valid.iter().map(|&i| probs[i]).collect();
            let dist = WeightedIndex::new(&valid_w).unwrap();
            let pick = valid[dist.sample(&mut rng)];
            raw_counts[pick] -= 1;
        }
    }

    for (i, (id, _)) in pool.iter().enumerate() {
        if raw_counts[i] > 0 {
            won.insert((*id).to_string(), raw_counts[i]);
        }
    }
    won
}

async fn check_season_user(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    req_season: &str,
    inactive_msg: &str,
) -> Option<(i64, i64, serde_json::Value)> {
    let user = message.from.as_ref()?;
    let chat_id = message.chat.id;
    let cfg = get_season_config(&state.db, &state.cache).await;
    if !cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false)
        || cfg.get("id").and_then(|v| v.as_str()) != Some(req_season)
    {
        let _ = bot.send_html(chat_id, inactive_msg).await;
        return None;
    }
    let Ok(data) = state.user_mgr.get_user_data(chat_id, user.id, None, None).await else {
        return None;
    };
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }
    Some((chat_id, user.id, data))
}

async fn run_spin_game(
    state: &AppState,
    bot: &BotClient,
    chat_id: i64,
    user_id: i64,
    u_data: &serde_json::Value,
    raw_args: &str,
    usage: &str,
    spin_prompt: &str,
    outcomes: [(f64, f64, &str); 5],
    title: &str,
    space_fmt: bool,
) {
    let Some(bet_str) = raw_args.split_whitespace().next() else {
        let _ = bot.send_html(chat_id, usage).await;
        return;
    };
    let Ok(bet) = bet_str.parse::<i64>() else {
        let _ = bot.send_html(chat_id, "Ставка должна быть числом.").await;
        return;
    };
    if !(100..=50_000_000).contains(&bet) {
        let _ = bot
            .send_html(chat_id, "Ставка должна быть от 100 до 50 000 000 сыроежек.")
            .await;
        return;
    }
    let _ = u_data;
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    {
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        let Ok(mut fresh) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
            return;
        };
        let bal = fresh.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        if (bal as i128) - (bet as i128) < -5000 {
            drop(_guard);
            let _ = bot
                .send_html(chat_id, "💸 Недостаточно средств! У вас лимит кредита.")
                .await;
            return;
        }
        fresh["balance"] = json!(bal - bet);
        state.user_mgr.set_in_cache(eff_cid, user_id, fresh).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
    }
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
    let sent = bot.send_html(chat_id, spin_prompt).await.ok();
    tokio::time::sleep(Duration::from_millis(800)).await;

    let rnd = { rand::thread_rng().gen::<f64>() };
    let mut picked = &outcomes[4];
    for o in &outcomes {
        if rnd < o.0 {
            picked = o;
            break;
        }
    }
    let profit = (bet as f64 * picked.1) as i64;
    if profit > 0 {
        let _ = state.user_mgr.update_user_balance(chat_id, user_id, profit, None).await;
    }
    let profit_str = if space_fmt { format_spaces(profit) } else { profit.to_string() };
    let bet_str_fmt = if space_fmt { format_spaces(bet) } else { bet.to_string() };
    let result_msg = picked.2.replace("{profit}", &profit_str);
    let final_text = format!(
        "{title}\n━━━━━━━━━━━━━━━━━━━━\n💰 Ставка: <b>{bet_str_fmt}</b> {}\n✨ {result_msg}\n━━━━━━━━━━━━━━━━━━━━",
        if space_fmt { "сыр." } else { "сыроежек" }
    );

    if let Some(m) = sent {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(chat_id, m.message_id, final_text))
            .await;
    } else {
        let _ = bot.send_html(chat_id, final_text).await;
    }
}

// ══════════════════════ ЛЕТО (summer) ══════════════════════
pub async fn cmd_beach_spin(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "summer",
        "☀️ Летний сезон сейчас не активен. Эта команда доступна только летом!",
    )
    .await
    else {
        return;
    };
    run_spin_game(
        state,
        bot,
        chat_id,
        user_id,
        &u_data,
        raw_args,
        "Использование: <code>/beach_spin [ставка]</code>",
        "🌊 <i>Крутим надувной круг фортуны...</i> 🌊",
        [
            (0.40, 0.0, "💧 Вы выиграли <b>Бутылку холодной воды</b>! Жара спала, но ставка сгорела. (0x)"),
            (0.70, 0.5, "🍦 Вы выиграли <b>Мороженое</b>! Частично освежает: возвращено <b>{profit}</b> сыроежек. (0.5x)"),
            (0.85, 1.5, "🕶️ Вы выиграли <b>Стильные солнцезащитные очки</b>! Выигрыш: <b>{profit}</b> сыроежек! (1.5x)"),
            (0.95, 2.5, "🏖️ Вы выиграли <b>Шезлонг под зонтиком</b>! Отличный отдых: выигрыш <b>{profit}</b> сыроежек! (2.5x)"),
            (1.01, 5.0, "🍹 <b>ДЖЕКПОТ ПЛЯЖНОЙ ВЕЧЕРИНКИ!</b> Все танцуют! Выигрыш: <b>{profit}</b> сыроежек! (5.0x)"),
        ],
        "🏖️ <b>ПЛЯЖНЫЙ СПИН:</b>",
        false,
    )
    .await;
}

pub async fn cmd_summer_case(state: &AppState, bot: &BotClient, message: &Message) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "summer",
        "☀️ Летний сезон сейчас не активен. Эта команда доступна только летом!",
    )
    .await
    else {
        return;
    };
    let case_price = 10_000_i64;
    let _ = u_data;
    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, user_id, -case_price, Some(0))
            .await,
        Ok(Some(_))
    ) {
        let _ = bot
            .send_html(chat_id, format!("💸 Летний кейс стоит <b>{case_price}</b> сыроежек. У вас недостаточно средств."))
            .await;
        return;
    }
    let sent = bot.send_html(chat_id, "🎁 <i>Открываем Летний Кейс...</i> 🐚").await.ok();
    tokio::time::sleep(Duration::from_millis(800)).await;

    let (reward, item, rarity, color) = {
        let mut rng = rand::thread_rng();
        let rnd: f64 = rng.gen();
        if rnd < 0.45 {
            let items = ["Сломанный надувной круг ⭕", "Подгоревшая кукуруза 🌽", "Пустая бутылка из-под крема от загара 🧴"];
            (rng.gen_range(1000..=4000), *items.choose(&mut rng).unwrap(), "Обычный", "⚪")
        } else if rnd < 0.80 {
            let items = ["Пляжное полотенце 🧣", "Холодный лимонад 🍹", "Мяч для пляжного волейбола 🏐"];
            (rng.gen_range(5000..=8000), *items.choose(&mut rng).unwrap(), "Редкий", "🔵")
        } else if rnd < 0.95 {
            let items = ["Солнцезащитные очки Ray-Ban 🕶️", "Билет в аквапарк 🎫", "Надувной матрас-фламинго 🦩"];
            (rng.gen_range(10000..=15000), *items.choose(&mut rng).unwrap(), "Эпический", "🟣")
        } else {
            let items = ["Скутер для дайвинга 🛵", "Ключи от пляжного бунгало 🔑🛖", "Золотой шезлонг 🏆🏖️"];
            (rng.gen_range(30000..=60000), *items.choose(&mut rng).unwrap(), "Легендарный", "🟡")
        }
    };
    let _ = state.user_mgr.update_user_balance(chat_id, user_id, reward, None).await;
    let txt = format!(
        "🎁 <b>ОТКРЫТИЕ ЛЕТНЕГО КЕЙСА:</b>\n━━━━━━━━━━━━━━━━━━━━\nСтоимость: <b>{case_price}</b> сыроежек\n\n{color} <b>Находка:</b> {item}\nРедкость: <b>{rarity}</b>\n💰 Награда из кейса: <b>{reward}</b> сыроежек!\n━━━━━━━━━━━━━━━━━━━━"
    );
    if let Some(m) = sent {
        let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, m.message_id, txt)).await;
    } else {
        let _ = bot.send_html(chat_id, txt).await;
    }
}

pub async fn cmd_resort_invest(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "summer",
        "☀️ Летний сезон сейчас не активен. Эта команда доступна только летом!",
    )
    .await
    else {
        return;
    };
    let _ = u_data;
    let cooldown = 7200.0;
    let now = now_secs();
    let Some(amt_str) = raw_args.split_whitespace().next() else {
        let _ = bot
            .send_html(chat_id, "Использование: <code>/resort_invest [сумма]</code>\n(Минимум 5000 сыроежек, максимум 500 000)")
            .await;
        return;
    };
    let Ok(amount) = amt_str.parse::<i64>() else {
        let _ = bot.send_html(chat_id, "Сумма должна быть числом.").await;
        return;
    };
    if !(5000..=500_000).contains(&amount) {
        let _ = bot
            .send_html(chat_id, "Сумма инвестиций должна быть от 5 000 до 500 000 сыроежек.")
            .await;
        return;
    }
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    {
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        let Ok(mut fresh) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
            return;
        };
        let last_invest = fresh.get("last_resort_invest_time").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if now - last_invest < cooldown {
            drop(_guard);
            let rem = (cooldown - (now - last_invest)) as i64;
            let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
            let _ = bot
                .send_html(chat_id, format!("⏳ Ваши курортные менеджеры еще не подготовили новые инвест-проекты. Подождите {h}ч {m}м {s}с."))
                .await;
            return;
        }
        let bal = fresh.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        if bal < amount {
            drop(_guard);
            let _ = bot
                .send_html(chat_id, "💸 У вас недостаточно средств для инвестирования такой суммы.")
                .await;
            return;
        }
        fresh["balance"] = json!(bal - amount);
        fresh["last_resort_invest_time"] = json!(now);
        state.user_mgr.set_in_cache(eff_cid, user_id, fresh).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
    }
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
    let sent = bot.send_html(chat_id, "🏨 <i>Инвестируем в строительство пляжного отеля...</i> 🏗️").await.ok();
    tokio::time::sleep(Duration::from_millis(800)).await;

    let rnd: f64 = { rand::thread_rng().gen() };
    let (profit, result_text) = if rnd < 0.45 {
        let p = (amount as f64 * 1.5) as i64;
        (p, format!("📈 <b>УСПЕХ!</b> Отель открылся вовремя. Вы получили обратно вашу инвестицию и доход: <b>{p}</b> сыроежек! (+50% прибыли)"))
    } else if rnd < 0.55 {
        let p = (amount as f64 * 2.5) as i64;
        (p, format!("🔥 <b>ТУРИСТИЧЕСКИЙ БУМ!</b> Наплыв туристов превзошел ожидания! Вы получили: <b>{p}</b> сыроежек! (+150% прибыли)"))
    } else {
        (0, "⛈️ <b>Форс-мажор!</b> Тропический ураган повредил инфраструктуру отеля. Инвестиции полностью сгорели.".into())
    };
    if profit > 0 {
        let _ = state.user_mgr.update_user_balance(chat_id, user_id, profit, None).await;
    }
    let txt = format!("🏖️ <b>ИНВЕСТИЦИИ В КУРОРТЫ:</b>\n━━━━━━━━━━━━━━━━━━━━\nИнвестировано: <b>{amount}</b> сыроежек\n\n{result_text}\n━━━━━━━━━━━━━━━━━━━━");
    if let Some(m) = sent {
        let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, m.message_id, txt)).await;
    } else {
        let _ = bot.send_html(chat_id, txt).await;
    }
}

// ══════════════════════ УЮТНАЯ ОСЕНЬ (cozy_autumn) ══════════════════════
pub async fn cmd_autumn_spin(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "cozy_autumn",
        "🍂 Сезон Уютной Осени сейчас не активен. Эта команда доступна только осенью!",
    )
    .await
    else {
        return;
    };
    run_spin_game(
        state,
        bot,
        chat_id,
        user_id,
        &u_data,
        raw_args,
        "Использование: <code>/autumn_spin [ставка]</code>",
        "🌧️ <i>Крутим осенний зонт фортуны под дождём...</i> 🍂",
        [
            (0.40, 0.0, "💧 <b>Холодная лужа!</b> Вы промочили ботинки, ставка уплыла по ручью. (0x)"),
            (0.70, 0.5, "🥾 <b>Резиновые сапоги:</b> Спасли от лужи! Возвращено <b>{profit}</b> сыроежек. (0.5x)"),
            (0.85, 1.5, "☕ <b>Кружка горячего кофе:</b> Согревает в непогоду! Выигрыш: <b>{profit}</b> сыроежек! (1.5x)"),
            (0.95, 2.5, "🧣 <b>Тёплый вязаный шарф:</b> Уютная защита от ветра! Выигрыш: <b>{profit}</b> сыроежек! (2.5x)"),
            (1.01, 5.0, "🛋️🔥 <b>СУПЕР-ДЖЕКПОТ УЮТА!</b> Тёплый плед и камин! Выигрыш: <b>{profit}</b> сыроежек! (5.0x)"),
        ],
        "🍂 <b>ОСЕННИЙ СПИН:</b>",
        false,
    )
    .await;
}

pub async fn cmd_cozy_case(state: &AppState, bot: &BotClient, message: &Message) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "cozy_autumn",
        "🍂 Сезон Уютной Осени сейчас не активен. Эта команда доступна только осенью!",
    )
    .await
    else {
        return;
    };
    let _ = u_data;
    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, user_id, -COZY_CASE_PRICE, Some(0))
            .await,
        Ok(Some(_))
    ) {
        let _ = bot
            .send_html(chat_id, format!("💸 Осенний кейс уюта стоит <b>{COZY_CASE_PRICE}</b> сыроежек. У вас недостаточно средств."))
            .await;
        return;
    }
    let sent = bot.send_html(chat_id, "🎁 <i>Открываем осеннюю коробку уюта...</i> ☕🍂").await.ok();
    tokio::time::sleep(Duration::from_millis(800)).await;

    const COZY_DROPS: &[(&str, &str, &str, &str, f64, i64, i64)] = &[
        ("autumn_scarf", "🧣 Тёплый вязаный шарф", "Обычный", "⚪", 35.0, 2000, 5000),
        ("pumpkin_pie", "🥧 Домашний тыквенный пирог", "Необычный", "🟢", 28.0, 4000, 8000),
        ("autumn_thermos", "☕ Термос с облепиховым чаем", "Редкий", "🔵", 20.0, 7000, 12000),
        ("autumn_sweater", "🦌 Свитер с оленями", "Эпический", "🟣", 11.0, 12000, 20000),
        ("golden_leaf", "🍁 Золотой кленовый лист", "Легендарный", "🟡", 5.0, 25000, 45000),
        ("cozy_plaid", "🛋️ Шерстяной клетчатый плед", "Мифический", "🔴", 1.0, 50000, 80000),
    ];
    let (id, name, rarity, color, cash) = {
        let mut rng = rand::thread_rng();
        let weights: Vec<f64> = COZY_DROPS.iter().map(|d| d.4).collect();
        let dist = WeightedIndex::new(&weights).unwrap();
        let c = COZY_DROPS[dist.sample(&mut rng)];
        (c.0, c.1, c.2, c.3, rng.gen_range(c.5..=c.6))
    };
    let _ = state.user_mgr.add_item_to_inventory(chat_id, user_id, id, 1, false).await;
    let _ = state.user_mgr.update_user_balance(chat_id, user_id, cash, None).await;
    let txt = format!(
        "🎁 <b>ОТКРЫТИЕ ОСЕННЕГО КЕЙСА УЮТА:</b>\n━━━━━━━━━━━━━━━━━━━━\nСтоимость: <b>{COZY_CASE_PRICE}</b> сыроежек\n\n{color} <b>Находка:</b> {name}\nРедкость: <b>{rarity}</b>\n💰 Согревающая заначка внутри: <b>+{cash}</b> сыроежек!\n\n✨ Предмет добавлен в ваш /inventory!\n━━━━━━━━━━━━━━━━━━━━"
    );
    if let Some(m) = sent {
        let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, m.message_id, txt)).await;
    } else {
        let _ = bot.send_html(chat_id, txt).await;
    }
}

pub async fn cmd_tea(state: &AppState, bot: &BotClient, message: &Message) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "cozy_autumn",
        "🍂 Сезон Уютной Осени сейчас не активен. Выпить согревающий чай можно только осенью!",
    )
    .await
    else {
        return;
    };
    let _ = u_data;
    let cooldown = 7200.0;
    let now = now_secs();
    let (name, reward) = {
        let mut rng = rand::thread_rng();
        let vars = [
            ("Чай с облепихой и мёдом 🍯", 3000, 6000),
            ("Пряный тыквенный латте с корицей 🥧", 4000, 7000),
            ("Чёрный чай с чабрецом и лимоном 🍋", 3500, 6500),
            ("Горячий какао с маршмеллоу 🍫", 4500, 8000),
            ("Глинтвейн с апельсином и гвоздикой 🍷", 5000, 9000),
        ];
        let v = vars.choose(&mut rng).unwrap();
        (v.0, rng.gen_range(v.1..=v.2))
    };
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    {
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        let Ok(mut fresh) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
            return;
        };
        let last_tea = fresh.get("last_tea_time").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if now - last_tea < cooldown {
            drop(_guard);
            let rem = (cooldown - (now - last_tea)) as i64;
            let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
            let _ = bot
                .send_html(chat_id, format!("☕ Вы ещё не допили прошлую кружку чая! До следующего чаепития: <b>{h}ч {m}м {s}с</b>."))
                .await;
            return;
        }
        let bal = fresh.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        fresh["balance"] = json!(bal.saturating_add(reward));
        fresh["last_tea_time"] = json!(now);
        state.user_mgr.set_in_cache(eff_cid, user_id, fresh).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
    }
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
    let cured = remove_disease(&state.user_mgr, chat_id, user_id, "autumn_blues").await;
    let cure_note = if cured {
        "\n✨ <i>Горячий напиток полностью развеял вашу осеннюю хандру!</i>"
    } else {
        ""
    };
    let _ = bot
        .send_html(
            chat_id,
            format!(
                "☕ <b>УЮТНОЕ ЧАЕПИТИЕ:</b>\n━━━━━━━━━━━━━━━━━━━━\nВы завернулись в тёплый плед и налили:\n🍵 <b>{name}</b>\n\nНа душе стало тепло и спокойно!\n💰 Получено: <b>+{reward}</b> сыроежек!{cure_note}\n━━━━━━━━━━━━━━━━━━━━"
            ),
        )
        .await;
}

// ══════════════════════ АНАЛОГОВЫЙ ХОРРОР (analog_horror) ══════════════════════
const VHS_DROPS: &[(&str, &str, &str, &str, f64, i64, i64)] = &[
    ("vhs_tape", "📼 Плёнка с помехами (VHS)", "Обычный", "⚪", 60.0, 500, 1500),
    ("vhs_player", "📼 Видеомагнитофон Panasonic", "Необычный", "🟢", 24.0, 1000, 2500),
    ("crt_tv", "📺 ЭЛТ-телевизор «Рубин-714»", "Редкий", "🔵", 10.0, 2000, 4000),
    ("anomaly_radio", "📻 Радиоприёмник аномалий", "Эпический", "🟣", 4.0, 3000, 7000),
    ("hi8_camera", "📹 Плёночная камера Hi8", "Легендарный", "🟡", 1.5, 5000, 15000),
    ("forbidden_tape", "📼 Запретная запись «НЕ СМОТРИ»", "Мифический", "🔴", 0.5, 20000, 40000),
];

pub async fn cmd_vhs_spin(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "analog_horror",
        "📼 Сезон Аналогового Хоррора сейчас не активен. Эта команда доступна только в этом сезоне!",
    )
    .await
    else {
        return;
    };
    run_spin_game(
        state,
        bot,
        chat_id,
        user_id,
        &u_data,
        raw_args,
        "Использование: <code>/vhs_spin [ставка]</code>",
        "📺 <i>Настраиваем частоту кинескопа... сквозь белый шум...</i> 📼",
        [
            (0.40, 0.0, "📺 <b>Белый шум:</b> Сплошные помехи и шипение динамиков. Сигнал потерян, ставка сгорела. (0x)"),
            (0.70, 0.5, "📺 <b>Испытательная таблица:</b> На экране настроечная таблица УИТ. Возвращено <b>{profit}</b> сыроежек. (0.5x)"),
            (0.85, 1.5, "📻 <b>Ночной радиоэфир:</b> Поймана скрытая волна! Выигрыш: <b>{profit}</b> сыроежек! (1.5x)"),
            (0.95, 2.5, "📼 <b>Засекреченный репортаж:</b> Кадры аномальной активности! Выигрыш: <b>{profit}</b> сыроежек! (2.5x)"),
            (1.01, 5.0, "📺👁️ <b>ИСТИННЫЙ АНАЛОГОВЫЙ СИГНАЛ! СУПЕР-ДЖЕКПОТ!</b> Экран вспыхнул ослепительным светом! Выигрыш: <b>{profit}</b> сыроежек! (5.0x)"),
        ],
        "📼 <b>АНАЛОГОВЫЙ ТЕЛЕСПИН:</b>",
        false,
    )
    .await;
}

async fn execute_batch_vhs_case(
    state: &AppState,
    bot: &BotClient,
    chat_id: i64,
    user_id: i64,
    req_count: i64,
    edit_msg_id: Option<i64>,
) {
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let (count, total_cost) = {
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        let Ok(mut u_data) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
            return;
        };
        let balance = u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        let max_affordable = (balance / VHS_CASE_PRICE).max(0);
        if max_affordable < 1 {
            drop(_guard);
            let txt = format!("💸 Аналоговый кейс стоит <b>{VHS_CASE_PRICE}</b> сыроежек. У вас недостаточно средств.");
            if let Some(mid) = edit_msg_id {
                let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, mid, txt)).await;
            } else {
                let _ = bot.send_html(chat_id, txt).await;
            }
            return;
        }
        let count = req_count.clamp(1, max_affordable);
        let total_cost = count * VHS_CASE_PRICE;
        u_data["balance"] = json!(balance - total_cost);
        state.user_mgr.set_in_cache(eff_cid, user_id, u_data).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        (count, total_cost)
    };
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

    let pool: Vec<(&str, f64)> = VHS_DROPS.iter().map(|d| (d.0, d.4)).collect();
    let won = allocate_batch_drops(count, &pool);
    let mut total_cash = 0_i64;
    {
        let mut rng = rand::thread_rng();
        for (it_id, &qty) in &won {
            if let Some(d) = VHS_DROPS.iter().find(|x| x.0 == it_id) {
                for _ in 0..qty.min(500) {
                    total_cash += rng.gen_range(d.5..=d.6);
                }
                if qty > 500 {
                    let avg = (d.5 + d.6) / 2;
                    total_cash += avg * (qty - 500);
                }
            }
        }
    }
    for (it_id, &qty) in &won {
        let _ = state.user_mgr.add_item_to_inventory(chat_id, user_id, it_id, qty, false).await;
    }
    if total_cash > 0 {
        let _ = state.user_mgr.update_user_balance(chat_id, user_id, total_cash, None).await;
    }

    let mut lines = vec![
        format!("📼 <b>ОТКРЫТИЕ АНАЛОГОВЫХ КЕЙСОВ ({} шт):</b>", format_spaces(count)),
        "━━━━━━━━━━━━━━━━━━━━".to_string(),
        format!("Потрачено: <b>{}</b> сыроежек", format_spaces(total_cost)),
        format!("💰 Найдено заначек внутри: <b>+{}</b> сыроежек!\n", format_spaces(total_cash)),
        "📹 <b>Полученное оборудование (даёт буст к /work!):</b>".to_string(),
    ];
    for (it_id, &qty) in &won {
        let obj = VHS_DROPS.iter().find(|x| x.0 == it_id);
        let (name, rarity, color) = obj.map(|o| (o.1, o.2, o.3)).unwrap_or((it_id.as_str(), "", "⚪"));
        lines.push(format!("▪️ {color} <b>{name}</b> — <b>{} шт.</b> ({rarity})", format_spaces(qty)));
    }
    lines.push("\n✨ Предметы добавлены в ваш /inventory!".into());
    lines.push("━━━━━━━━━━━━━━━━━━━━".into());
    let out = lines.join("\n");
    if let Some(mid) = edit_msg_id {
        let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, mid, out)).await;
    } else {
        let _ = bot.send_html(chat_id, out).await;
    }
}

pub async fn cmd_vhs_case(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "analog_horror",
        "📼 Сезон Аналогового Хоррора сейчас не активен. Эта команда доступна только в этом сезоне!",
    )
    .await
    else {
        return;
    };
    let balance = u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let max_cases = (balance / VHS_CASE_PRICE).max(0);
    if max_cases < 1 {
        let _ = bot
            .send_html(chat_id, format!("💸 Аналоговый кейс стоит <b>{VHS_CASE_PRICE}</b> сыроежек. У вас недостаточно средств."))
            .await;
        return;
    }
    if let Some(arg) = raw_args.split_whitespace().next() {
        let count = if matches!(arg.to_lowercase().as_str(), "all" | "все" | "макс" | "max") {
            max_cases
        } else {
            arg.parse::<i64>().unwrap_or(1)
        };
        let sent = bot
            .send_html(chat_id, format!("📼 <i>Открываем {count} аналоговых кейсов...</i> 📺"))
            .await
            .ok();
        execute_batch_vhs_case(state, bot, chat_id, user_id, count, sent.map(|m| m.message_id)).await;
        return;
    }

    let mut b = InlineKeyboardBuilder::new().button("🎁 1 кейс (20k)", format!("vhs_case_do_1_{user_id}"));
    if max_cases >= 5 {
        b = b.button("🎁 5 кейсов (100k)", format!("vhs_case_do_5_{user_id}"));
    }
    if max_cases >= 50 {
        b = b.button("🎁 50 кейсов (1M)", format!("vhs_case_do_50_{user_id}"));
    }
    let kb = b
        .button(format!("🔥 НА ВСЕ ДЕНЬГИ ({max_cases} шт)"), format!("vhs_case_do_all_{user_id}"))
        .adjust(1)
        .as_markup();

    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "📼 <b>ОТКРЫТИЕ АНАЛОГОВЫХ КЕЙСОВ ОБОРУДОВАНИЯ</b> 📼\n\n\
                     Стоимость 1 кейса: <b>{VHS_CASE_PRICE}</b> сыроежек.\n\
                     Ваш баланс: <b>{balance}</b> сыр. (Доступно: <b>{max_cases} шт.</b>)\n\n\
                     <i>Внутри: кассеты VHS, видеомагнитофоны, ЭЛТ-телевизоры, камеры Hi8 и запретные записи, дающие постоянный буст к заработку на /work!</i>\n\n\
                     Выберите количество кейсов:"
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cb_vhs_case_do(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    let (target_qty_str, owner_id) = if parts.len() >= 5 {
        (parts[3], parts[4].parse::<i64>().ok())
    } else {
        (*parts.last().unwrap_or(&"1"), None)
    };
    if owner_id.is_some_and(|oid| oid != cb.from.id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Это меню кейсов другого игрока! Напишите /vhs_case для вызова своего меню."), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else { return };
    let max_cases = (u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) / VHS_CASE_PRICE).max(0);
    let qty = if target_qty_str == "all" {
        max_cases
    } else {
        target_qty_str.parse::<i64>().unwrap_or(1)
    };
    if max_cases < 1 || qty < 1 {
        let _ = bot.answer_callback_query(&cb.id, Some("💸 Недостаточно средств для открытия кейсов!"), true).await;
        return;
    }
    let qty = qty.min(max_cases);
    let _ = bot.answer_callback_query(&cb.id, Some(&format!("Открываем {qty} кейсов...")), false).await;
    execute_batch_vhs_case(state, bot, chat_id, user_id, qty, Some(msg.message_id)).await;
}

pub async fn cmd_tape(state: &AppState, bot: &BotClient, message: &Message) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "analog_horror",
        "📼 Сезон Аналогового Хоррора сейчас не активен. Просматривать плёнки можно только в этом сезоне!",
    )
    .await
    else {
        return;
    };
    let _ = u_data;
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let cooldown = 7200.0;
    let now = now_secs();
    let (title, reward) = {
        let mut rng = rand::thread_rng();
        let vars = [
            ("«ОБНАРУЖЕНИЕ АНОМАЛИЙ НА ЧАСТОТЕ 462 МГц» 📡", 4000, 7000),
            ("«ИНСТРУКЦИЯ ПО ВЫЖИВАНИЮ: ПРИЗНАКИ АЛЬТЕРНАТИВОВ» 👤", 5000, 8500),
            ("«НОЧНОЙ АРХИВ ТЕЛЕКАНАЛА: СЕКРЕТНЫЙ ЭФИР 1989» 📺", 4500, 7500),
            ("«УЧЕБНАЯ ЗАПИСЬ: КАЛИБРОВКА КИНЕСКОПА В УСЛОВИЯХ ИСКАЖЕНИЙ» 🛠", 4000, 8000),
            ("«НЕИЗВЕСТНЫЙ СИГНАЛ: СЪЁМКА В ЛЕСНОМ МАССИВЕ» 📹", 5500, 9000),
        ];
        let v = vars.choose(&mut rng).unwrap();
        (v.0, rng.gen_range(v.1..=v.2))
    };
    {
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        let Ok(mut fresh) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
            return;
        };
        let last_tape = fresh.get("last_tape_time").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if now - last_tape < cooldown {
            drop(_guard);
            let rem = (cooldown - (now - last_tape)) as i64;
            let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
            let _ = bot
                .send_html(chat_id, format!("📼 Видеомагнитофон перегрелся! До следующего просмотра кассеты: <b>{h}ч {m}м {s}с</b>."))
                .await;
            return;
        }
        let bal = fresh.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        fresh["balance"] = json!(bal.saturating_add(reward));
        fresh["last_tape_time"] = json!(now);
        state.user_mgr.set_in_cache(eff_cid, user_id, fresh).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
    }
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
    let cured = remove_disease(&state.user_mgr, chat_id, user_id, "vhs_syndrome").await;
    let cure_note = if cured {
        "\n✨ <i>Просмотр инструктажа полностью снял ваш Аналоговый синдром!</i>"
    } else {
        ""
    };
    let _ = bot
        .send_html(
            chat_id,
            format!(
                "📼 <b>ПРОСМОТР АНАЛОГОВОЙ ЗАПИСИ:</b>\n━━━━━━━━━━━━━━━━━━━━\nВы вставили кассету в видеомагнитофон...\nСквозь рябь помех воспроизводится:\n📽️ <b>{title}</b>\n\nВы зафиксировали данные и получили выплату от исследователей аномалий!\n💰 Получено: <b>+{reward}</b> сыроежек!{cure_note}\n━━━━━━━━━━━━━━━━━━━━"
            ),
        )
        .await;
}

// ══════════════════════ ТАЙНИЙ БАНИЙ (tayniy_baniy) ══════════════════════
async fn execute_batch_banya_case(
    state: &AppState,
    bot: &BotClient,
    chat_id: i64,
    user_id: i64,
    req_count: i64,
    edit_msg_id: Option<i64>,
) {
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let (count, total_cost) = {
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        let Ok(mut u_data) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
            return;
        };
        let balance = u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        let max_affordable = (balance / BANYA_CASE_PRICE).max(0);
        if max_affordable < 1 {
            drop(_guard);
            let txt = format!("💸 Банный кейс стоит <b>{BANYA_CASE_PRICE}</b> сыроежек. У вас недостаточно средств.");
            if let Some(mid) = edit_msg_id {
                let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, mid, txt)).await;
            } else {
                let _ = bot.send_html(chat_id, txt).await;
            }
            return;
        }
        let count = req_count.clamp(1, max_affordable);
        let total_cost = count * BANYA_CASE_PRICE;
        u_data["balance"] = json!(balance - total_cost);
        state.user_mgr.set_in_cache(eff_cid, user_id, u_data).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        (count, total_cost)
    };
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

    let is_creator = user_id == state.config.creator_id || state.config.creator_ids.contains(&user_id);
    let pool: Vec<(&str, f64)> = if is_creator {
        BANYA_DICTORS_LIST[6..].iter().map(|d| (d.id, 1.0)).collect()
    } else {
        BANYA_DICTORS_LIST.iter().map(|d| (d.id, d.weight)).collect()
    };
    let won = allocate_batch_drops(count, &pool);
    for (d_id, &qty) in &won {
        let _ = state.user_mgr.add_item_to_inventory(chat_id, user_id, d_id, qty, false).await;
    }

    let mut lines = vec![
        format!("🎁 <b>ОТКРЫТИЕ БАННЫХ КЕЙСОВ ({} шт):</b>", format_spaces(count)),
        "━━━━━━━━━━━━━━━━━━━━".to_string(),
        format!("Потрачено: <b>{}</b> сыроежек\n", format_spaces(total_cost)),
        "🖤🐇 <b>Выпавшие дикторы:</b>".to_string(),
    ];
    for (d_id, &qty) in &won {
        let obj = BANYA_DICTORS_LIST.iter().find(|d| d.id == d_id);
        let (name, rarity, color) = obj.map(|o| (o.name, o.rarity, o.color)).unwrap_or((d_id.as_str(), "", "🖤"));
        lines.push(format!("▪️ {color} <b>{name}</b> — <b>{} шт.</b> ({rarity})", format_spaces(qty)));
    }
    lines.push("\n✨ Предметы добавлены в ваш /inventory!".into());
    lines.push("━━━━━━━━━━━━━━━━━━━━".into());
    let out = lines.join("\n");
    if let Some(mid) = edit_msg_id {
        let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, mid, out)).await;
    } else {
        let _ = bot.send_html(chat_id, out).await;
    }
}

pub async fn cmd_banya_case(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "tayniy_baniy",
        "🛁 Сезон Дикторов Тайний Баний сейчас не активен. Эта команда доступна только в этом сезоне!",
    )
    .await
    else {
        return;
    };
    let balance = u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let max_cases = (balance / BANYA_CASE_PRICE).max(0);
    if max_cases < 1 {
        let _ = bot
            .send_html(chat_id, format!("💸 Банный кейс стоит <b>{BANYA_CASE_PRICE}</b> сыроежек. У вас недостаточно средств."))
            .await;
        return;
    }
    if let Some(arg) = raw_args.split_whitespace().next() {
        let count = if matches!(arg.to_lowercase().as_str(), "all" | "все" | "макс" | "max") {
            max_cases
        } else {
            arg.parse::<i64>().unwrap_or(1)
        };
        let sent = bot
            .send_html(chat_id, format!("🛁 <i>Открываем {count} банных кейсов...</i> 🧖‍♂️"))
            .await
            .ok();
        execute_batch_banya_case(state, bot, chat_id, user_id, count, sent.map(|m| m.message_id)).await;
        return;
    }

    let mut b = InlineKeyboardBuilder::new().button("🎁 1 кейс (12k)", format!("banya_case_do_1_{user_id}"));
    if max_cases >= 5 {
        b = b.button("🎁 5 кейсов (60k)", format!("banya_case_do_5_{user_id}"));
    }
    if max_cases >= 50 {
        b = b.button("🎁 50 кейсов (600k)", format!("banya_case_do_50_{user_id}"));
    }
    let kb = b
        .button(format!("🔥 НА ВСЕ ДЕНЬГИ ({max_cases} шт)"), format!("banya_case_do_all_{user_id}"))
        .adjust(1)
        .as_markup();
    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "🛁 <b>ОТКРЫТИЕ БАННЫХ КЕЙСОВ ДИКТОРОВ</b> 🛁\n\n\
                     Стоимость 1 кейса: <b>{BANYA_CASE_PRICE}</b> сыроежек.\n\
                     Ваш баланс: <b>{balance}</b> сыр. (Доступно для открытия: <b>{max_cases} шт.</b>)\n\n\
                     Выберите количество кейсов для открытия:"
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

pub async fn cb_banya_case_do(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    let (target_qty_str, owner_id) = if parts.len() >= 5 {
        (parts[3], parts[4].parse::<i64>().ok())
    } else {
        (*parts.last().unwrap_or(&"1"), None)
    };
    if owner_id.is_some_and(|oid| oid != cb.from.id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Это меню кейсов другого игрока! Напишите /banya_case для вызова своего меню."), true)
            .await;
        return;
    }
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else { return };
    let max_cases = (u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) / BANYA_CASE_PRICE).max(0);
    let qty = if target_qty_str == "all" {
        max_cases
    } else {
        target_qty_str.parse::<i64>().unwrap_or(1)
    };
    if max_cases < 1 || qty < 1 {
        let _ = bot.answer_callback_query(&cb.id, Some("💸 У вас недостаточно средств для открытия кейсов!"), true).await;
        return;
    }
    let qty = qty.min(max_cases);
    let _ = bot.answer_callback_query(&cb.id, Some(&format!("Открываем {qty} кейсов...")), false).await;
    execute_batch_banya_case(state, bot, chat_id, user_id, qty, Some(msg.message_id)).await;
}

pub async fn cmd_banya_spin(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "tayniy_baniy",
        "🛁 Сезон Дикторов Тайний Баний сейчас не активен. Эта команда доступна только в этом сезоне!",
    )
    .await
    else {
        return;
    };
    run_spin_game(
        state,
        bot,
        chat_id,
        user_id,
        &u_data,
        raw_args,
        "Использование: <code>/banya_spin [ставка]</code>",
        "🛁 <i>Поддаем жару в печку... Подкидываем дрова...</i> 💨",
        [
            (0.40, 0.0, "💨 Весь пар ушел в трубу! Ставка сгорела. (0x)"),
            (0.70, 0.5, "🧼 Нашли кусочек старого мыла: возвращено <b>{profit}</b> сыроежек. (0.5x)"),
            (0.85, 1.5, "🌿 Свежий березовый веник! Выигрыш: <b>{profit}</b> сыроежек! (1.5x)"),
            (0.95, 2.5, "🍻 Холодное пиво и раки! Прекрасно попарились: выигрыш <b>{profit}</b> сыроежек! (2.5x)"),
            (1.01, 5.0, "🧖‍♂️ <b>ЦАРСКИЙ ПАР! ДЖЕКПОТ!</b> Выигрыш: <b>{profit}</b> сыроежек! (5.0x)"),
        ],
        "🧖‍♂️ <b>БАННЫЙ СПИН:</b>",
        false,
    )
    .await;
}

fn dictor_prefix(id: &str) -> &'static str {
    match id {
        "dictor_common" => "⚪️ Обычный диктор (черный кролик 🖤🐇) лениво бурчит из-под веника: ",
        "dictor_simple" => "⚪️ Простой диктор (черный кролик 🖤🐇) скромно пикает на полке: ",
        "dictor_basic" => "⚪️ Базовый диктор (черный кролик 🖤🐇) ровным голосом вещает: ",
        "dictor_uncommon" => "🟢 Необычный диктор (черный кролик 🖤🐇) бодро говорит, подливая воду: ",
        "dictor_rare" => "🔵 Редкий диктор (черный кролик 🖤🐇) глубокомысленно вздыхает: ",
        "dictor_epic" => "🟣 Эпический диктор (черный кролик 🖤🐇) загадочно шепчет в облаке пара: ",
        "dictor_legendary" => "🟡 Легендарный диктор (черный кролик 🖤🐇) авторитетно провозглашает: ",
        "dictor_mythic" => "🔴 Мифический диктор (черный кролик 🖤🐇) из глубин бани предсказывает: ",
        "dictor_cosmic" => "🌌 Космический диктор (черный кролик 🖤🐇) вещает сквозь звездный туман: ",
        "dictor_divine" => "⚡ Божественный диктор (черный кролик 🖤🐇) громогласно вещает с небесных полков: ",
        "dictor_shadow" => "👤 Теневой диктор (черный кролик 🖤🐇) шепчет из темного угла предбанника: ",
        "dictor_abyss" => "🕳 Диктор бездны (черный кролик 🖤🐇) эхом доносит из бездонной бочки: ",
        "dictor_elder" => "⏳ Древний диктор (черный кролик 🖤🐇) хрипло скрипит вековой мудростью: ",
        "dictor_chaos" => "🌀 Диктор хаоса (черный кролик 🖤🐇) безумно смеется сквозь пар: ",
        "dictor_void" => "🌌 Диктор пустоты (черный кролик 🖤🐇) беззвучно проецирует мысли: ",
        "dictor_infinity" => "♾ Бесконечный диктор (черный кролик 🖤🐇) говорит сразу на всех языках: ",
        "dictor_secret" => "🤫 Секретный диктор (черный кролик 🖤🐇) тайно передает на ухо: ",
        "dictor_emperor" => "👑 Императорский диктор (черный кролик 🖤🐇) величественно повелевает: ",
        "dictor_ghost" => "👻 Призрачный диктор (черный кролик 🖤🐇) леденящим голосом завывает: ",
        "dictor_immortal" => "🪐 Бессмертный диктор (черный кролик 🖤🐇) вечно произносит: ",
        _ => "🧖‍♂️ Диктор говорит: ",
    }
}

pub async fn cmd_banya_dictor(state: &AppState, bot: &BotClient, message: &Message) {
    let Some((chat_id, _user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "tayniy_baniy",
        "🛁 Сезон Дикторов Тайний Баний сейчас не активен. Эта команда доступна только в этом сезоне!",
    )
    .await
    else {
        return;
    };
    let inv = u_data.get("inventory").and_then(|v| v.as_object());
    let chosen = BANYA_DICTORS_LIST.iter().rev().find(|d| {
        inv.and_then(|m| m.get(d.id)).and_then(|v| v.as_i64()).unwrap_or(0) > 0
    });
    let Some(spec) = chosen else {
        let _ = bot
            .send_html(chat_id, "🛁 <b>У вас нет ни одного диктора тайний баний!</b>\nОткройте банный кейс: <code>/banya_case</code>")
            .await;
        return;
    };
    let answers = [
        "Бесспорно", "Предрешено", "Никаких сомнений", "Определённо да", "Можешь быть уверен в этом",
        "Мне кажется — «да»", "Вероятнее всего", "Хорошие перспективы", "Знаки говорят — «да»", "Да",
        "Пока не ясно, попробуй снова", "Спроси позже", "Лучше не рассказывать", "Сейчас нельзя предсказать",
        "Сконцентрируйся и спроси опять", "Даже не думай", "Мой ответ — «нет»", "По моим данным — «нет»",
        "Перспективы не очень хорошие", "Весьма сомнительно",
    ];
    let ans = { *answers.choose(&mut rand::thread_rng()).unwrap() };
    let _ = bot
        .send_html(chat_id, format!("🎱 {}<b>«{ans}»</b>", dictor_prefix(spec.id)))
        .await;

    let voice_name = if matches!(
        spec.id,
        "dictor_cosmic" | "dictor_divine" | "dictor_secret" | "dictor_immortal"
    ) {
        "ru-RU-SvetlanaNeural"
    } else {
        "ru-RU-DmitryNeural"
    };
    if let Some(voice_bytes) =
        crate::tts_utils::text_to_speech_voice(&format!("Диктор говорит: {ans}"), voice_name, "ru")
            .await
    {
        let _ = bot
            .send_voice(chat_id, "dictor_voice.mp3", voice_bytes, None, None)
            .await;
    }
}

async fn render_banya_craft_page(
    state: &AppState,
    bot: &BotClient,
    chat_id: i64,
    user_id: i64,
    page: usize,
    edit_msg_id: Option<i64>,
) {
    let cfg = get_season_config(&state.db, &state.cache).await;
    if !cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false)
        || cfg.get("id").and_then(|v| v.as_str()) != Some("tayniy_baniy")
    {
        let txt = "🛁 Сезон Дикторов Тайний Баний сейчас не активен!";
        if let Some(mid) = edit_msg_id {
            let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, mid, txt)).await;
        } else {
            let _ = bot.send_html(chat_id, txt).await;
        }
        return;
    }
    let Ok(u_data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else { return };
    if u_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }
    let inv = u_data.get("inventory").and_then(|v| v.as_object());
    let mut craftable: Vec<(&str, &str, i64)> = Vec::new();
    for idx in 0..BANYA_DICTORS_LIST.len().saturating_sub(1) {
        let d_id = BANYA_DICTORS_LIST[idx].id;
        let next_id = BANYA_DICTORS_LIST[idx + 1].id;
        let cnt = inv.and_then(|m| m.get(d_id)).and_then(|v| v.as_i64()).unwrap_or(0);
        if cnt >= 3 {
            craftable.push((d_id, next_id, cnt));
        }
    }

    if craftable.is_empty() {
        let txt = "🧪 <b>АПГРЕЙДЕР ДИКТОРОВ ТАЙНИЙ БАНИЙ:</b>\n━━━━━━━━━━━━━━━━━━━━\nДля улучшения необходимо <b>3 одинаковых диктора</b> одного ранга.\nРецепт: <b>3 Диктора (Ранг N) ➔ 1 Диктор (Ранг N+1)</b>\nШанс успеха: <b>85%</b>!\n\n❌ У вас пока нет 3 одинаковых дикторов. Открывайте кейсы <code>/banya_case</code> или ищите их на работе <code>/work</code>!";
        if let Some(mid) = edit_msg_id {
            let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, mid, txt)).await;
        } else {
            let _ = bot.send_html(chat_id, txt).await;
        }
        return;
    }

    let page_size = 3;
    let total_pages = craftable.len().div_ceil(page_size).max(1);
    let page = page.min(total_pages - 1);
    let start = page * page_size;
    let end = (start + page_size).min(craftable.len());

    let mut lines = vec![
        "🧪 <b>АПГРЕЙДЕР ДИКТОРОВ ТАЙНИЙ БАНИЙ</b> 🧪\n".to_string(),
        format!("<i>Показаны от простых до легендарных (Стр. {} из {total_pages}):</i>\n", page + 1),
    ];
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    for &(d_id, next_id, cnt) in &craftable[start..end] {
        let curr_name = find_item(d_id).map(|i| i.name).unwrap_or(d_id);
        let next_name = find_item(next_id).map(|i| i.name).unwrap_or(next_id);
        lines.push(format!("▪️ <b>{curr_name}</b> ({cnt} шт) ➔ <code>{next_name}</code>"));
        rows.push(vec![InlineKeyboardButton {
            text: format!("🧪 {curr_name} ({cnt} шт) ➔ {next_name}"),
            callback_data: Some(format!("banya_craft_sel_{d_id}")),
            url: None,
            web_app: None,
        }]);
    }
    let nav_row = vec![
        InlineKeyboardButton {
            text: if page > 0 { "⬅️ Назад".into() } else { "🛑 Начало".into() },
            callback_data: Some(if page > 0 { format!("banya_craft_page_{}", page - 1) } else { "none".into() }),
            url: None,
            web_app: None,
        },
        InlineKeyboardButton {
            text: format!("📄 {}/{total_pages}", page + 1),
            callback_data: Some("none".into()),
            url: None,
            web_app: None,
        },
        InlineKeyboardButton {
            text: if page + 1 < total_pages { "Вперед ➡️".into() } else { "🛑 Конец".into() },
            callback_data: Some(if page + 1 < total_pages { format!("banya_craft_page_{}", page + 1) } else { "none".into() }),
            url: None,
            web_app: None,
        },
    ];
    rows.push(nav_row);
    let markup = InlineKeyboardMarkup { inline_keyboard: rows };
    let text_out = lines.join("\n");
    if let Some(mid) = edit_msg_id {
        let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, mid, text_out).markup(Some(markup))).await;
    } else {
        let _ = bot.send_message(SendMessageParams::new(chat_id, text_out).markup(Some(markup))).await;
    }
}

pub async fn cmd_banya_craft(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    render_banya_craft_page(state, bot, message.chat.id, user.id, 0, None).await;
}

pub async fn cb_banya_craft(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    if let Some(p_str) = data.strip_prefix("banya_craft_page_") {
        let page = p_str.parse::<usize>().unwrap_or(0);
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        render_banya_craft_page(state, bot, chat_id, user_id, page, Some(msg.message_id)).await;
        return;
    }
    if data == "banya_craft_back" {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        render_banya_craft_page(state, bot, chat_id, user_id, 0, Some(msg.message_id)).await;
        return;
    }
    if let Some(d_id) = data.strip_prefix("banya_craft_sel_") {
        let Ok(u_data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else { return };
        let count = u_data.get("inventory").and_then(|v| v.get(d_id)).and_then(|v| v.as_i64()).unwrap_or(0);
        if count < 3 {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ У вас недостаточно этих дикторов (нужно минимум 3 шт)."), true)
                .await;
            return;
        }
        let Some(curr_idx) = BANYA_DICTORS_LIST.iter().position(|d| d.id == d_id) else {
            let _ = bot.answer_callback_query(&cb.id, Some("❌ Нельзя улучшить этот ранг дикторов."), true).await;
            return;
        };
        if curr_idx + 1 >= BANYA_DICTORS_LIST.len() {
            let _ = bot.answer_callback_query(&cb.id, Some("❌ Нельзя улучшить этот ранг дикторов."), true).await;
            return;
        }
        let next_id = BANYA_DICTORS_LIST[curr_idx + 1].id;
        let curr_name = find_item(d_id).map(|i| i.name).unwrap_or(d_id);
        let next_name = find_item(next_id).map(|i| i.name).unwrap_or(next_id);
        let max_crafts = count / 3;
        let mut opts = vec![1_i64];
        if max_crafts >= 2 {
            opts.push(2);
        }
        if max_crafts >= 5 {
            opts.push(5);
        }
        if !opts.contains(&max_crafts) {
            opts.push(max_crafts);
        }
        let mut b = InlineKeyboardBuilder::new();
        for c_qty in opts {
            let lbl = if c_qty == max_crafts {
                format!("🔥 ВСЕ ({c_qty} крафтов)")
            } else {
                format!("🧪 {c_qty} крафт ({} шт)", c_qty * 3)
            };
            b = b.button(lbl, format!("banya_craft_do_{d_id}:{c_qty}:{user_id}"));
        }
        let kb = b.button("⬅️ Назад к выбору", "banya_craft_back").adjust(1).as_markup();
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    format!(
                        "🔥 <b>НАСТРОЙКА АПГРЕЙДА</b> 🔥\n\n\
                         Предмет: <b>{curr_name}</b>\n\
                         В наличии: <b>{count} шт.</b> (Максимум крафтов: <b>{max_crafts}</b>)\n\
                         Цель: <code>{next_name}</code>\n\n\
                         Выберите количество одновременных апгрейдов:"
                    ),
                )
                .markup(Some(kb)),
            )
            .await;
        return;
    }

    if let Some(raw) = data.strip_prefix("banya_craft_do_") {
        let (d_id, qty, owner_id) = if raw.contains(':') {
            let p: Vec<&str> = raw.split(':').collect();
            (
                p[0],
                p.get(1).and_then(|s| s.parse::<i64>().ok()).unwrap_or(1),
                p.get(2).and_then(|s| s.parse::<i64>().ok()),
            )
        } else if let Some((l, r)) = raw.rsplit_once('_') {
            (l, r.parse::<i64>().unwrap_or(1), None)
        } else {
            return;
        };
        if owner_id.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Это меню крафта другого игрока! Напишите /banya_craft для вызова своего меню."), true)
                .await;
            return;
        }
        if qty <= 0 {
            let _ = bot.answer_callback_query(&cb.id, Some("❌ Некорректное количество."), true).await;
            return;
        }
        let Some(curr_idx) = BANYA_DICTORS_LIST.iter().position(|d| d.id == d_id) else {
            let _ = bot.answer_callback_query(&cb.id, Some("❌ Ошибка ранга диктора."), true).await;
            return;
        };
        if curr_idx + 1 >= BANYA_DICTORS_LIST.len() {
            let _ = bot.answer_callback_query(&cb.id, Some("❌ Ошибка ранга диктора."), true).await;
            return;
        }
        let next_id = BANYA_DICTORS_LIST[curr_idx + 1].id;
        let curr_name = find_item(d_id).map(|i| i.name).unwrap_or(d_id);
        let next_name = find_item(next_id).map(|i| i.name).unwrap_or(next_id);

        let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
        let (succ, fail, total_consumed) = {
            let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
            let _guard = lock.lock().await;
            let Ok(mut u_data) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
                return;
            };
            let count = u_data.get("inventory").and_then(|v| v.get(d_id)).and_then(|v| v.as_i64()).unwrap_or(0);
            let Some(req_count) = qty.checked_mul(3) else {
                drop(_guard);
                let _ = bot.answer_callback_query(&cb.id, Some("❌ Слишком большое количество."), true).await;
                return;
            };
            if count < req_count {
                drop(_guard);
                let _ = bot
                    .answer_callback_query(&cb.id, Some(&format!("❌ Нужно {req_count} шт., а у вас в наличии {count} шт.")), true)
                    .await;
                return;
            }
            let (succ, fail) = {
                let mut rng = rand::thread_rng();
                let mut s = 0_i64;
                let mut f = 0_i64;
                for _ in 0..qty {
                    if rng.gen::<f64>() < 0.85 {
                        s += 1;
                    } else {
                        f += 1;
                    }
                }
                (s, f)
            };
            let total_consumed = succ * 3 + fail * 2;
            let mut inv = u_data
                .get("inventory")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            let rem = count - total_consumed;
            if rem <= 0 {
                inv.remove(d_id);
            } else {
                inv.insert(d_id.to_string(), json!(rem));
            }
            if succ > 0 {
                let prev_next = inv.get(next_id).and_then(|v| v.as_i64()).unwrap_or(0);
                inv.insert(next_id.to_string(), json!(prev_next.saturating_add(succ)));
            }
            u_data["inventory"] = serde_json::Value::Object(inv);
            state.user_mgr.set_in_cache(eff_cid, user_id, u_data).await;
            state.user_mgr.mark_dirty(eff_cid, user_id);
            (succ, fail, total_consumed)
        };
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
        let _ = bot.answer_callback_query(&cb.id, Some(&format!("Готово: +{succ} {next_name}")), false).await;
        let txt = format!(
            "🔥 <b>РЕЗУЛЬТАТЫ МАССОВОГО АПГРЕЙДА!</b> 🔥\n\n\
             Всего попыток: <b>{qty}</b>\n\
             Потрачено ингредиентов: <b>{total_consumed}x {curr_name}</b>\n\n\
             ✅ Успешных попыток: <b>{succ}</b> ➔ Получено: <b>+{succ}x {next_name}</b>\n\
             💥 Сгорели в печи (неудачи): <b>{fail}</b> (спасен {fail}x {curr_name})\n\n\
             Предметы обновлены в вашем /inventory!"
        );
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, txt))
            .await;
    }
}

pub async fn cmd_give_dictor(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id && !state.config.creator_ids.contains(&user.id) {
        return;
    }
    let chat_id = message.chat.id;
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    let (target_uid, mut dictor_id) = if let Some(rep) = &message.reply_to_message {
        let Some(tu) = &rep.from else { return };
        (tu.id, args.first().map(|s| s.to_lowercase()).unwrap_or_default())
    } else {
        if args.len() < 2 {
            let _ = bot
                .send_html(
                    chat_id,
                    "❌ Использование:\n\
                     1. С ответом на сообщение: <code>/give_dictor [ID_диктора]</code>\n\
                     2. Без ответа: <code>/give_dictor [ID_пользователя] [ID_диктора]</code>",
                )
                .await;
            return;
        }
        let Ok(uid) = args[0].parse::<i64>() else {
            let _ = bot.send_html(chat_id, "❌ ID пользователя должен быть числом.").await;
            return;
        };
        (uid, args[1].to_lowercase())
    };

    if !dictor_id.is_empty() && !dictor_id.starts_with("dictor_") {
        let cand = format!("dictor_{dictor_id}");
        if find_item(&cand).is_some() {
            dictor_id = cand;
        }
    }
    let Some(item) = find_item(&dictor_id).filter(|_| dictor_id.starts_with("dictor_")) else {
        let list: Vec<&str> = BANYA_DICTORS_LIST
            .iter()
            .map(|d| d.id.trim_start_matches("dictor_"))
            .collect();
        let _ = bot
            .send_html(chat_id, format!("❌ Диктор не найден. Доступные ID:\n<code>{}</code>", list.join(", ")))
            .await;
        return;
    };
    match state.user_mgr.add_item_to_inventory(chat_id, target_uid, item.id, 1, false).await {
        Ok(true) => {
            let _ = bot
                .send_html(
                    chat_id,
                    format!("✅ Диктор <b>{}</b> успешно выдан пользователю <code>{target_uid}</code>!", item.name),
                )
                .await;
        }
        _ => {
            let _ = bot
                .send_html(chat_id, "❌ Не удалось выдать диктора (пользователь не найден в БД чата).")
                .await;
        }
    }
}

// ══════════════════════ НОВЫЙ ГОД (new_year_prep) ══════════════════════
pub async fn cmd_ny_spin(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "new_year_prep",
        "🎄 Сезон «Подготовка к Новому Году» сейчас не активен!",
    )
    .await
    else {
        return;
    };
    run_spin_game(
        state,
        bot,
        chat_id,
        user_id,
        &u_data,
        raw_args,
        "Использование: <code>/ny_spin [ставка]</code>",
        "🎄 <i>Раскручиваем новогоднюю гирлянду удачи...</i> ❄️✨",
        [
            (0.35, 0.0, "❄️ <b>Хлопушка без конфетти:</b> Ставка сгорела в сугробе. (0x)"),
            (0.65, 0.7, "🍊 <b>Половинка мандарина:</b> Возвращено <b>{profit}</b> сыр. (0.7x)"),
            (0.85, 1.5, "🥂 <b>Искристый тост:</b> Выигрыш: <b>{profit}</b> сыр.! (1.5x)"),
            (0.96, 2.5, "🎁 <b>Подарок под ёлкой:</b> Выигрыш: <b>{profit}</b> сыр.! (2.5x)"),
            (1.01, 5.0, "🎅 <b>СУПЕР-ДЖЕКПОТ ДЕДА МОРОЗА!</b> Выигрыш: <b>{profit}</b> сыр.! (5.0x)"),
        ],
        "🎄 <b>НОВОГОДНИЙ СПИН:</b>",
        true,
    )
    .await;
}

pub async fn cmd_ny_case(state: &AppState, bot: &BotClient, message: &Message) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "new_year_prep",
        "🎄 Сезон «Подготовка к Новому Году» сейчас не активен!",
    )
    .await
    else {
        return;
    };
    let _ = u_data;
    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, user_id, -NY_CASE_PRICE, Some(0))
            .await,
        Ok(Some(_))
    ) {
        let _ = bot
            .send_html(
                chat_id,
                format!("🎁 Новогодний подарок стоит <b>{}</b> сыроежек. У вас недостаточно средств.", format_spaces(NY_CASE_PRICE)),
            )
            .await;
        return;
    }
    let sent = bot
        .send_html(chat_id, "🎁 <i>Разворачиваем шуршащую обёртку под ёлкой...</i> 🎄")
        .await
        .ok();
    tokio::time::sleep(Duration::from_millis(800)).await;

    const DROPS: &[(&str, i64, i64, i64, f64)] = &[
        ("⚪️ Бенгальские огни", 8_000, 14_000, 4, 40.0),
        ("🟢 Килограмм мандаринов", 14_000, 22_000, 10, 30.0),
        ("🔵 Тазик оливье", 20_000, 32_000, 18, 17.0),
        ("🟣 Золотая гирлянда", 30_000, 50_000, 30, 9.0),
        ("🟡 Секретный мешок Деда Мороза", 55_000, 95_000, 60, 4.0),
    ];
    let (item_name, cash, shards) = {
        let mut rng = rand::thread_rng();
        let weights: Vec<f64> = DROPS.iter().map(|d| d.4).collect();
        let dist = WeightedIndex::new(&weights).unwrap();
        let c = DROPS[dist.sample(&mut rng)];
        (c.0, rng.gen_range(c.1..=c.2), c.3)
    };
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    {
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        if let Ok(mut fresh) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await {
            let cur_bal = fresh.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
            let cur_shards = fresh.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0);
            fresh["balance"] = json!(cur_bal.saturating_add(cash));
            fresh["card_shards"] = json!(cur_shards.saturating_add(shards));
            state.user_mgr.set_in_cache(eff_cid, user_id, fresh).await;
            state.user_mgr.mark_dirty(eff_cid, user_id);
        }
    }
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

    let txt = format!(
        "🎁 <b>ОТКРЫТИЕ НОВОГОДНЕГО ПОДАРКА:</b>\n━━━━━━━━━━━━━━━━━━━━\nВнутри: <b>{item_name}</b>\n💰 Сыроежек: <b>+{}</b> сыр.\n🧀 Осколков карт: <b>+{shards}</b> 🧀\n━━━━━━━━━━━━━━━━━━━━",
        format_spaces(cash)
    );
    if let Some(m) = sent {
        let _ = bot.edit_message_text(EditMessageTextParams::new(chat_id, m.message_id, txt)).await;
    } else {
        let _ = bot.send_html(chat_id, txt).await;
    }
}

pub async fn cmd_mandarin(state: &AppState, bot: &BotClient, message: &Message) {
    let Some((chat_id, user_id, u_data)) = check_season_user(
        state,
        bot,
        message,
        "new_year_prep",
        "🍊 Мандарины подают только в сезоне «Подготовка к Новому Году»!",
    )
    .await
    else {
        return;
    };
    let _ = u_data;
    let cooldown = 3600.0;
    let now = now_secs();
    let reward = { rand::thread_rng().gen_range(2500..=6500) };
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    {
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let _guard = lock.lock().await;
        let Ok(mut fresh) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
            return;
        };
        let last_m = fresh.get("last_mandarin_time").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if now - last_m < cooldown {
            drop(_guard);
            let rem = (cooldown - (now - last_m)) as i64;
            let (mins, secs) = (rem / 60, rem % 60);
            let _ = bot
                .send_html(chat_id, format!("🍊 Вы уже объелись мандаринами! Следующая порция через <b>{mins}м {secs}с</b>."))
                .await;
            return;
        }
        let cur_bal = fresh.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        fresh["balance"] = json!(cur_bal.saturating_add(reward));
        fresh["last_mandarin_time"] = json!(now);
        state.user_mgr.set_in_cache(eff_cid, user_id, fresh).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
    }
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;
    let cured = remove_disease(&state.user_mgr, chat_id, user_id, "tangerine_allergy").await;
    let cure_note = if cured {
        "\n✨ <i>Витамин C снял мандариновый передоз!</i>"
    } else {
        ""
    };
    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🍊 <b>НОВОГОДНИЙ ПЕРЕКУС:</b>\nВы почистили пару сочных мандаринов и почувствовали приближение Нового Года!\n💰 Настроение и премия: <b>+{}</b> сыр.{cure_note}",
                format_spaces(reward)
            ),
        )
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_drop_allocator_conserves_exact_count() {
        let pool = [("a", 60.0), ("b", 30.0), ("c", 10.0)];
        let small = allocate_batch_drops(50, &pool);
        assert_eq!(small.values().sum::<i64>(), 50);
        let large = allocate_batch_drops(100_000, &pool);
        assert_eq!(large.values().sum::<i64>(), 100_000);
        assert!(large["a"] > large["c"]);
    }
}
