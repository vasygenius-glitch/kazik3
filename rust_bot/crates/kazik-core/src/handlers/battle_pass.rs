use std::collections::HashMap;
use std::path::PathBuf;

use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, InlineKeyboardMarkup,
    Message, SendMessageParams,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tracing::error;

use crate::escape::escape_html;
use crate::state::AppState;

pub const PREMIUM_PRICE: i64 = 25_000;
pub const MAX_LEVEL: usize = 20;
pub const XP_PER_LEVEL: i64 = 1_000;

#[derive(Clone, Copy)]
pub struct BpReward {
    pub coins: i64,
    pub xp_boost: i64,
    pub perk: Option<&'static str>,
}

pub const FREE_REWARDS: [BpReward; 20] = [
    BpReward { coins: 500, xp_boost: 0, perk: None },
    BpReward { coins: 750, xp_boost: 0, perk: None },
    BpReward { coins: 1_000, xp_boost: 0, perk: None },
    BpReward { coins: 1_000, xp_boost: 5, perk: None },
    BpReward { coins: 1_500, xp_boost: 0, perk: None },
    BpReward { coins: 1_500, xp_boost: 0, perk: None },
    BpReward { coins: 2_000, xp_boost: 10, perk: None },
    BpReward { coins: 2_000, xp_boost: 0, perk: None },
    BpReward { coins: 2_500, xp_boost: 0, perk: None },
    BpReward { coins: 2_500, xp_boost: 15, perk: Some("🎖️ Ветеран") },
    BpReward { coins: 3_000, xp_boost: 0, perk: None },
    BpReward { coins: 3_000, xp_boost: 0, perk: None },
    BpReward { coins: 3_500, xp_boost: 20, perk: None },
    BpReward { coins: 3_500, xp_boost: 0, perk: None },
    BpReward { coins: 4_000, xp_boost: 0, perk: None },
    BpReward { coins: 4_000, xp_boost: 25, perk: None },
    BpReward { coins: 5_000, xp_boost: 0, perk: None },
    BpReward { coins: 5_000, xp_boost: 0, perk: None },
    BpReward { coins: 6_000, xp_boost: 30, perk: None },
    BpReward { coins: 10_000, xp_boost: 0, perk: Some("🏆 Легенда сезона") },
];

pub const PREMIUM_REWARDS: [BpReward; 20] = [
    BpReward { coins: 1_500, xp_boost: 10, perk: None },
    BpReward { coins: 2_000, xp_boost: 0, perk: None },
    BpReward { coins: 2_500, xp_boost: 0, perk: None },
    BpReward { coins: 3_000, xp_boost: 15, perk: None },
    BpReward { coins: 3_500, xp_boost: 0, perk: None },
    BpReward { coins: 4_000, xp_boost: 0, perk: None },
    BpReward { coins: 5_000, xp_boost: 20, perk: Some("⭐ Элита") },
    BpReward { coins: 5_000, xp_boost: 0, perk: None },
    BpReward { coins: 6_000, xp_boost: 0, perk: None },
    BpReward { coins: 7_000, xp_boost: 25, perk: Some("💎 Алмазный статус") },
    BpReward { coins: 7_000, xp_boost: 0, perk: None },
    BpReward { coins: 8_000, xp_boost: 0, perk: None },
    BpReward { coins: 9_000, xp_boost: 30, perk: None },
    BpReward { coins: 9_000, xp_boost: 0, perk: None },
    BpReward { coins: 10_000, xp_boost: 0, perk: None },
    BpReward { coins: 11_000, xp_boost: 35, perk: None },
    BpReward { coins: 12_000, xp_boost: 0, perk: None },
    BpReward { coins: 13_000, xp_boost: 0, perk: None },
    BpReward { coins: 15_000, xp_boost: 40, perk: Some("👑 Королевский статус") },
    BpReward { coins: 25_000, xp_boost: 50, perk: Some("🌟 Абсолютный чемпион") },
];

pub struct QuestDef {
    pub id: &'static str,
    pub name: &'static str,
    pub goal: i64,
    pub xp: i64,
    pub coins: i64,
}

pub const QUEST_POOL: &[QuestDef] = &[
    QuestDef {
        id: "play_games",
        name: "Сыграть 5 любых игр в казино",
        goal: 5,
        xp: 500,
        coins: 1_000,
    },
    QuestDef {
        id: "win_duel",
        name: "Победить в дуэли (/duel)",
        goal: 1,
        xp: 750,
        coins: 1_500,
    },
    QuestDef {
        id: "total_bets",
        name: "Сделать суммарно ставок на 5,000 монет",
        goal: 5_000,
        xp: 600,
        coins: 2_000,
    },
    QuestDef {
        id: "win_streak",
        name: "Выиграть 3 раза подряд в любой игре",
        goal: 3,
        xp: 800,
        coins: 1_800,
    },
];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct QuestEntry {
    pub progress: i64,
    pub claimed: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UserQuestsState {
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub quests: HashMap<String, QuestEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UserBpRecord {
    pub xp: i64,
    pub level: usize,
    pub premium: bool,
    #[serde(default)]
    pub claimed_free: Vec<usize>,
    #[serde(default)]
    pub claimed_premium: Vec<usize>,
    #[serde(default)]
    pub quests: UserQuestsState,
}

impl Default for UserBpRecord {
    fn default() -> Self {
        Self {
            xp: 0,
            level: 1,
            premium: false,
            claimed_free: Vec::new(),
            claimed_premium: Vec::new(),
            quests: UserQuestsState::default(),
        }
    }
}

pub struct BattlePassStore {
    file_path: PathBuf,
    records: Mutex<HashMap<String, UserBpRecord>>,
    save_lock: Mutex<()>,
}

impl BattlePassStore {
    pub fn new(data_dir: PathBuf) -> Self {
        let file_path = std::env::var("BATTLE_PASS_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| data_dir.join("battle_pass.json"));
        Self {
            file_path,
            records: Mutex::new(HashMap::new()),
            save_lock: Mutex::new(()),
        }
    }

    pub async fn load(&self) {
        if let Ok(raw) = tokio::fs::read_to_string(&self.file_path).await {
            if let Ok(map) = serde_json::from_str::<HashMap<String, UserBpRecord>>(&raw) {
                *self.records.lock().await = map;
            }
        }
    }

    pub async fn save(&self) {
        let _save_guard = self.save_lock.lock().await;
        let snap = self.records.lock().await.clone();
        if let Some(parent) = self.file_path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let Ok(json_str) = serde_json::to_string_pretty(&snap) else {
            return;
        };
        let tmp = self.file_path.with_extension("tmp");
        if let Err(e) = tokio::fs::write(&tmp, json_str).await {
            error!("Failed writing battle_pass tmp: {e}");
            return;
        }
        let _ = tokio::fs::rename(&tmp, &self.file_path).await;
    }

    pub async fn reset_all(&self) {
        self.records.lock().await.clear();
        self.save().await;
    }
}

fn today_str() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

fn fmt_commas(n: i64) -> String {
    let neg = n < 0;
    let s = n.unsigned_abs().to_string();
    let mut rev = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            rev.push(',');
        }
        rev.push(ch);
    }
    if neg {
        rev.push('-');
    }
    rev.chars().rev().collect()
}

fn calc_xp_boost(bp: &UserBpRecord) -> i64 {
    let mut total = 0;
    for &idx in &bp.claimed_free {
        if idx < MAX_LEVEL {
            total += FREE_REWARDS[idx].xp_boost;
        }
    }
    if bp.premium {
        for &idx in &bp.claimed_premium {
            if idx < MAX_LEVEL {
                total += PREMIUM_REWARDS[idx].xp_boost;
            }
        }
    }
    total
}

fn ensure_today_quests(bp: &mut UserBpRecord) {
    let today = today_str();
    if bp.quests.date != today {
        bp.quests.date = today;
        bp.quests.quests.clear();
        for q in QUEST_POOL {
            bp.quests.quests.insert(
                q.id.to_string(),
                QuestEntry {
                    progress: 0,
                    claimed: false,
                },
            );
        }
    }
}

fn claimable_levels(bp: &UserBpRecord, track: &str) -> Vec<usize> {
    let (rewards, claimed) = if track == "free" {
        (&FREE_REWARDS, &bp.claimed_free)
    } else {
        (&PREMIUM_REWARDS, &bp.claimed_premium)
    };
    (0..MAX_LEVEL)
        .filter(|&idx| (idx + 1) <= bp.level && !claimed.contains(&idx) && rewards[idx].coins > 0)
        .collect()
}

fn make_progress_bar(current: i64, total: i64, length: usize) -> String {
    let filled = if total > 0 {
        ((length as f64) * (current as f64) / (total as f64)) as usize
    } else {
        0
    }
    .min(length);
    format!("{}{}", "█".repeat(filled), "░".repeat(length - filled))
}

fn bp_main_keyboard(has_premium: bool, has_claimable: bool) -> InlineKeyboardMarkup {
    let mut b = InlineKeyboardBuilder::new();
    if has_claimable {
        b = b.button("🎁 Забрать награды", "bp:claim_all");
    }
    if !has_premium {
        b = b.button("👑 Купить Premium (25,000 🪙)", "bp:buy_premium");
    }
    b = b
        .button("📜 Ежедневные квесты", "bp:quests")
        .button("📊 Таблица уровней", "bp:levels_table");
    b.adjust(1).as_markup()
}

fn compose_bp_message(bp: &UserBpRecord) -> String {
    let bar = make_progress_bar(bp.xp, XP_PER_LEVEL, 10);
    let boost = calc_xp_boost(bp);
    let cf = claimable_levels(bp, "free");
    let cp = if bp.premium {
        claimable_levels(bp, "premium")
    } else {
        Vec::new()
    };
    let total_claimable = cf.len() + cp.len();

    let mut lines = vec![
        "🎮 <b>Боевой пропуск — Сезон 1</b>".to_string(),
        String::new(),
        format!("👤 Уровень: <b>{}</b> / {MAX_LEVEL}", bp.level),
        format!(
            "{} пропуск",
            if bp.premium { "👑 Premium" } else { "🆓 Бесплатный" }
        ),
        String::new(),
        format!("📈 Опыт: <b>[{bar}] {}/{XP_PER_LEVEL} XP</b>", bp.xp),
    ];
    if boost > 0 {
        lines.push(format!("⚡ Бонус XP: +{boost}%"));
    }
    lines.push(String::new());
    if total_claimable > 0 {
        lines.push(format!("🎁 Доступно наград для получения: <b>{total_claimable}</b>"));
    } else {
        lines.push("✅ Все доступные награды уже получены!".to_string());
    }
    if bp.level >= MAX_LEVEL {
        lines.push("\n🏆 <b>Максимальный уровень достигнут!</b>".to_string());
    }
    lines.join("\n")
}

pub async fn add_bp_xp(state: &AppState, chat_id: i64, user_id: i64, xp: i64) -> (usize, bool) {
    let key = format!("{}:{user_id}", state.user_mgr.resolve_chat_id(chat_id, user_id));
    let (lvl, up) = {
        let mut map = state.battle_pass.records.lock().await;
        let bp = map.entry(key).or_default();
        let boost = calc_xp_boost(bp);
        let boosted_xp = ((xp as f64) * (1.0 + (boost as f64) / 100.0)) as i64;
        bp.xp += boosted_xp;
        let old = bp.level;
        while bp.level < MAX_LEVEL && bp.xp >= (bp.level as i64) * XP_PER_LEVEL {
            bp.xp -= (bp.level as i64) * XP_PER_LEVEL;
            bp.level += 1;
        }
        if bp.level >= MAX_LEVEL {
            bp.level = MAX_LEVEL;
        }
        (bp.level, bp.level > old)
    };
    state.battle_pass.save().await;
    (lvl, up)
}

pub async fn update_quest_progress(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    quest_type: &str,
    amount: i64,
) {
    let Some(qdef) = QUEST_POOL.iter().find(|q| q.id == quest_type) else {
        return;
    };
    let key = format!("{}:{user_id}", state.user_mgr.resolve_chat_id(chat_id, user_id));
    {
        let mut map = state.battle_pass.records.lock().await;
        let bp = map.entry(key).or_default();
        ensure_today_quests(bp);
        if let Some(entry) = bp.quests.quests.get_mut(quest_type) {
            if entry.claimed {
                return;
            }
            entry.progress = (entry.progress + amount).min(qdef.goal);
        }
    }
    state.battle_pass.save().await;
}

fn compose_quests_message(bp: &mut UserBpRecord) -> (String, InlineKeyboardMarkup) {
    ensure_today_quests(bp);
    let mut lines = vec![
        "📜 <b>Ежедневные задания</b>".to_string(),
        format!("📅 {}", escape_html(&bp.quests.date)),
        String::new(),
    ];
    let mut b = InlineKeyboardBuilder::new();
    for q in QUEST_POOL {
        let entry = bp.quests.quests.get(q.id).cloned().unwrap_or_default();
        let done = entry.progress >= q.goal;
        let (icon, status) = if entry.claimed {
            ("✅", "Награда получена!")
        } else if done {
            b = b.button(format!("✅ Забрать: {}", q.name), format!("bp:claim_quest:{}", q.id));
            ("🎉", "Готово — забери награду!")
        } else {
            ("⏳", "В процессе")
        };
        lines.push(format!(
            "{icon} <b>{}</b> ({}/{})\n   💰 {} монет | ✨ {} XP — {}",
            escape_html(q.name),
            entry.progress,
            q.goal,
            fmt_commas(q.coins),
            q.xp,
            escape_html(status)
        ));
        lines.push(String::new());
    }
    b = b.button("🔙 Назад к Боевому пропуску", "bp:main");
    (lines.join("\n"), b.adjust(1).as_markup())
}

fn compose_levels_table() -> String {
    let mut lines = vec![
        "📊 <b>Таблица уровней Боевого пропуска</b>".to_string(),
        String::new(),
        "<code>Лвл │ Бесплатно         │ Premium</code>".to_string(),
        "<code>────┼───────────────────┼───────────────────</code>".to_string(),
    ];
    let fmt_r = |r: &BpReward| -> String {
        let mut p = vec![format!("{:>6}🪙", fmt_commas(r.coins))];
        if r.xp_boost > 0 {
            p.push(format!("+{}%XP", r.xp_boost));
        }
        if let Some(perk) = r.perk {
            p.push(perk.to_string());
        }
        p.join(" ")
    };
    for idx in 0..MAX_LEVEL {
        let lvl = idx + 1;
        lines.push(format!(
            "<code>{:>3} │ {:<17} │ {}</code>",
            lvl,
            fmt_r(&FREE_REWARDS[idx]),
            fmt_r(&PREMIUM_REWARDS[idx])
        ));
    }
    lines.join("\n")
}

pub async fn cmd_battlepass(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let key = format!(
        "{}:{}",
        state.user_mgr.resolve_chat_id(message.chat.id, user.id),
        user.id
    );
    let (text, kb) = {
        let mut map = state.battle_pass.records.lock().await;
        let bp = map.entry(key).or_default();
        let has_claimable = !claimable_levels(bp, "free").is_empty()
            || (bp.premium && !claimable_levels(bp, "premium").is_empty());
        (
            compose_bp_message(bp),
            bp_main_keyboard(bp.premium, has_claimable),
        )
    };
    let _ = bot
        .send_message(SendMessageParams::new(message.chat.id, text).markup(Some(kb)))
        .await;
}

pub async fn cmd_quests(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let key = format!(
        "{}:{}",
        state.user_mgr.resolve_chat_id(message.chat.id, user.id),
        user.id
    );
    let (text, kb) = {
        let mut map = state.battle_pass.records.lock().await;
        let bp = map.entry(key).or_default();
        compose_quests_message(bp)
    };
    let _ = bot
        .send_message(SendMessageParams::new(message.chat.id, text).markup(Some(kb)))
        .await;
}

pub async fn cmd_bp_buy(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    process_buy_premium(state, bot, message.chat.id, user.id, None).await;
}

async fn process_buy_premium(
    state: &AppState,
    bot: &BotClient,
    chat_id: i64,
    user_id: i64,
    cb_edit: Option<(&CallbackQuery, i64)>,
) {
    let key = format!("{}:{user_id}", state.user_mgr.resolve_chat_id(chat_id, user_id));
    let already_prem = {
        let mut map = state.battle_pass.records.lock().await;
        map.entry(key.clone()).or_default().premium
    };
    if already_prem {
        let txt = "👑 У вас уже есть <b>Premium Боевой пропуск</b>!";
        if let Some((cb, _)) = cb_edit {
            let _ = bot.answer_callback_query(&cb.id, Some(txt), true).await;
        } else {
            let _ = bot.send_html(chat_id, txt).await;
        }
        return;
    }

    let res = state
        .user_mgr
        .update_user_balance(chat_id, user_id, -PREMIUM_PRICE, Some(0))
        .await;
    let Ok(Some(new_balance)) = res else {
        let txt = format!(
            "❌ <b>Недостаточно монет!</b>\nДля покупки Premium пропуска нужно <b>{} 🪙</b>.",
            fmt_commas(PREMIUM_PRICE)
        );
        if let Some((cb, mid)) = cb_edit {
            let _ = bot
                .answer_callback_query(&cb.id, Some("❌ Недостаточно монет!"), true)
                .await;
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(chat_id, mid, txt))
                .await;
        } else {
            let _ = bot.send_html(chat_id, txt).await;
        }
        return;
    };

    let raced = {
        let mut map = state.battle_pass.records.lock().await;
        let bp = map.entry(key).or_default();
        if bp.premium {
            true
        } else {
            bp.premium = true;
            false
        }
    };
    if raced {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, PREMIUM_PRICE, None)
            .await;
        let txt = "👑 У вас уже есть <b>Premium Боевой пропуск</b>!";
        if let Some((cb, _)) = cb_edit {
            let _ = bot.answer_callback_query(&cb.id, Some(txt), true).await;
        } else {
            let _ = bot.send_html(chat_id, txt).await;
        }
        return;
    }
    state.battle_pass.save().await;

    let success_text = format!(
        "👑 <b>Premium Боевой пропуск активирован!</b>\n\n\
         💳 Баланс: {} монет\n\n\
         🎁 Теперь вам доступны эксклюзивные Premium-награды за каждый уровень!\n\
         Используйте /bp чтобы забрать их.",
        fmt_commas(new_balance)
    );
    if let Some((cb, mid)) = cb_edit {
        let _ = bot
            .answer_callback_query(&cb.id, Some("👑 Premium активирован!"), false)
            .await;
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(chat_id, mid, success_text))
            .await;
    } else {
        let _ = bot.send_html(chat_id, success_text).await;
    }
}

pub async fn handle_bp_callback(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let key = format!("{}:{user_id}", state.user_mgr.resolve_chat_id(chat_id, user_id));

    match data {
        "bp:main" => {
            let (text, kb) = {
                let mut map = state.battle_pass.records.lock().await;
                let bp = map.entry(key).or_default();
                let has_claimable = !claimable_levels(bp, "free").is_empty()
                    || (bp.premium && !claimable_levels(bp, "premium").is_empty());
                (
                    compose_bp_message(bp),
                    bp_main_keyboard(bp.premium, has_claimable),
                )
            };
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(kb)))
                .await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "bp:claim_all" => {
            let claim_res = {
                let mut map = state.battle_pass.records.lock().await;
                let bp = map.entry(key.clone()).or_default();
                let fl = claimable_levels(bp, "free");
                let pl = if bp.premium {
                    claimable_levels(bp, "premium")
                } else {
                    Vec::new()
                };
                if fl.is_empty() && pl.is_empty() {
                    None
                } else {
                    let mut coins = 0_i64;
                    let mut boost = 0_i64;
                    let mut perks = Vec::new();
                    for &idx in &fl {
                        coins += FREE_REWARDS[idx].coins;
                        boost += FREE_REWARDS[idx].xp_boost;
                        if let Some(pk) = FREE_REWARDS[idx].perk {
                            perks.push(pk);
                        }
                    }
                    for &idx in &pl {
                        coins += PREMIUM_REWARDS[idx].coins;
                        boost += PREMIUM_REWARDS[idx].xp_boost;
                        if let Some(pk) = PREMIUM_REWARDS[idx].perk {
                            perks.push(pk);
                        }
                    }
                    bp.claimed_free.extend(fl.iter().copied());
                    bp.claimed_premium.extend(pl.iter().copied());
                    Some((fl, pl, coins, boost, perks))
                }
            };
            let Some((free_lvls, prem_lvls, total_coins, total_boost, perks)) = claim_res else {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("🤷 Нет доступных наград для получения."), true)
                    .await;
                return;
            };
            let _ = (&free_lvls, &prem_lvls);
            let new_bal = if total_coins > 0 {
                state
                    .user_mgr
                    .update_user_balance(chat_id, user_id, total_coins, None)
                    .await
                    .ok()
                    .flatten()
            } else {
                None
            };
            state.battle_pass.save().await;

            let mut lines = vec![
                "🎁 Награды получены!".to_string(),
                String::new(),
                format!("💰 +{} монет", fmt_commas(total_coins)),
            ];
            if let Some(nb) = new_bal {
                lines.push(format!("💳 Баланс: {} монет", fmt_commas(nb)));
            }
            if total_boost > 0 {
                lines.push(format!("⚡ +{total_boost}% бонус XP активирован!"));
            }
            for pk in perks {
                lines.push(format!("✨ Статус: {pk}"));
            }
            let alert: String = lines.join("\n").chars().take(200).collect();
            let _ = bot.answer_callback_query(&cb.id, Some(&alert), true).await;

            let (text, kb) = {
                let mut map = state.battle_pass.records.lock().await;
                let bp = map.entry(key).or_default();
                let has_claimable = !claimable_levels(bp, "free").is_empty()
                    || (bp.premium && !claimable_levels(bp, "premium").is_empty());
                (
                    compose_bp_message(bp),
                    bp_main_keyboard(bp.premium, has_claimable),
                )
            };
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(kb)))
                .await;
        }
        "bp:buy_premium" => {
            process_buy_premium(state, bot, chat_id, user_id, Some((cb, msg.message_id))).await;
        }
        "bp:quests" => {
            let (text, kb) = {
                let mut map = state.battle_pass.records.lock().await;
                let bp = map.entry(key).or_default();
                compose_quests_message(bp)
            };
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(kb)))
                .await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "bp:levels_table" => {
            let kb = InlineKeyboardBuilder::new()
                .button("🔙 Назад к Боевому пропуску", "bp:main")
                .adjust(1)
                .as_markup();
            let _ = bot
                .edit_message_text(
                    EditMessageTextParams::new(chat_id, msg.message_id, compose_levels_table())
                        .markup(Some(kb)),
                )
                .await;
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        _ => {
            if let Some(quest_id) = data.strip_prefix("bp:claim_quest:") {
                let Some(qdef) = QUEST_POOL.iter().find(|q| q.id == quest_id) else {
                    let _ = bot
                        .answer_callback_query(&cb.id, Some("❌ Квест не найден."), true)
                        .await;
                    return;
                };
                let err_msg = {
                    let mut map = state.battle_pass.records.lock().await;
                    let bp = map.entry(key.clone()).or_default();
                    ensure_today_quests(bp);
                    if let Some(entry) = bp.quests.quests.get_mut(quest_id) {
                        if entry.claimed {
                            Some("✅ Награда уже получена!")
                        } else if entry.progress < qdef.goal {
                            Some("⏳ Квест ещё не выполнен!")
                        } else {
                            entry.claimed = true;
                            None
                        }
                    } else {
                        Some("❌ Квест не найден на сегодня.")
                    }
                };
                if let Some(em) = err_msg {
                    let _ = bot.answer_callback_query(&cb.id, Some(em), true).await;
                    return;
                }

                let new_bal = state
                    .user_mgr
                    .update_user_balance(chat_id, user_id, qdef.coins, None)
                    .await
                    .ok()
                    .flatten();
                let (new_lvl, leveled_up) = add_bp_xp(state, chat_id, user_id, qdef.xp).await;

                let mut lines = vec![
                    format!("🎉 Квест выполнен: {}", qdef.name),
                    String::new(),
                    format!("💰 +{} монет", fmt_commas(qdef.coins)),
                    format!("✨ +{} XP к Боевому пропуску", qdef.xp),
                ];
                if let Some(nb) = new_bal {
                    lines.push(format!("💳 Баланс: {} монет", fmt_commas(nb)));
                }
                if leveled_up {
                    lines.push(format!("\n🎊 Новый уровень: {new_lvl}! Проверь /bp для наград!"));
                }
                let alert: String = lines.join("\n").chars().take(200).collect();
                let _ = bot.answer_callback_query(&cb.id, Some(&alert), true).await;

                let (text, kb) = {
                    let mut map = state.battle_pass.records.lock().await;
                    let bp = map.entry(key).or_default();
                    compose_quests_message(bp)
                };
                let _ = bot
                    .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(kb)))
                    .await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battle_pass_reward_tables_have_20_levels() {
        assert_eq!(FREE_REWARDS.len(), 20);
        assert_eq!(PREMIUM_REWARDS.len(), 20);
        let mut bp = UserBpRecord::default();
        assert_eq!(claimable_levels(&bp, "free"), vec![0]);
        bp.level = 3;
        assert_eq!(claimable_levels(&bp, "free"), vec![0, 1, 2]);
        bp.claimed_free.push(0);
        assert_eq!(claimable_levels(&bp, "free"), vec![1, 2]);
        assert!(compose_levels_table().contains("Абсолютный чемпион"));
    }
}
