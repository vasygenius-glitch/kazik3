use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, InlineKeyboardButton,
    InlineKeyboardMarkup, Message, SendMessageParams,
};
use rand::Rng;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::crash_render::{render_crash_chart_png, CrashTheme, RenderRequest};
use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::state::AppState;

pub const MIN_BET: i64 = 100;
pub const MAX_BET: i64 = 50_000_000;
pub const CREDIT_LIMIT: i64 = -5000;
pub const MAX_FLIGHT_STEPS: usize = 28;
const INSTANT_CRASH_CHANCE: i64 = 10;
const GROWTH_BASE: f64 = 0.046;
const GROWTH_EXP: f64 = 1.36;
const FRAME_DELAY_MS: u64 = 650;
const ACH_PAGE_SIZE: usize = 6;
const SEP: &str = "━━━━━━━━━━━━━━━━━━━━━━━━━";

const PRESET_BETS: &[i64] = &[100, 500, 1000, 5000, 10_000, 50_000, 100_000, 500_000];
const AUTO_PRESETS: &[f64] = &[1.5, 2.0, 3.0, 5.0, 10.0, 25.0];

pub fn multiplier_at_step(step: usize) -> f64 {
    let val = 1.00 + (step as f64).powf(GROWTH_EXP) * GROWTH_BASE;
    (val * 100.0).round() / 100.0
}

pub fn format_amount(amount: i64) -> String {
    let sign = if amount < 0 { "-" } else { "" };
    let a = amount.unsigned_abs() as f64;
    if a >= 1_000_000_000.0 {
        format!("{sign}{:.2}B", a / 1_000_000_000.0)
    } else if a >= 1_000_000.0 {
        format!("{sign}{:.2}M", a / 1_000_000.0)
    } else if a >= 1_000.0 {
        format!("{sign}{:.1}K", a / 1_000.0)
    } else {
        format!("{sign}{}", amount.unsigned_abs())
    }
}

pub fn progress_bar(value: f64, maximum: f64, length: usize) -> String {
    if maximum <= 0.0 {
        return "░".repeat(length);
    }
    let ratio = (value / maximum).clamp(0.0, 1.0);
    let filled = ((ratio * length as f64).round() as usize).min(length);
    format!("{}{}", "█".repeat(filled), "░".repeat(length - filled))
}

fn format_date_dmy(ts: f64) -> String {
    let secs = (ts as i64).max(0);
    let z = secs / 86400 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = y + if m <= 2 { 1 } else { 0 };
    format!("{d:02}.{m:02}.{yr:04}")
}

fn current_hour_msk() -> i64 {
    let ts = now_secs() as i64 + 3 * 3600;
    ts.rem_euclid(86400) / 3600
}

// ═════════════════════════════════════════════════════════════════════
//                          ACHIEVEMENT SYSTEM (38 defs)
// ═════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    Epic,
    Legendary,
    Mythic,
}

impl Rarity {
    fn label(&self) -> &'static str {
        match self {
            Rarity::Common => "Обычное",
            Rarity::Uncommon => "Необычное",
            Rarity::Rare => "Редкое",
            Rarity::Epic => "Эпическое",
            Rarity::Legendary => "Легендарное",
            Rarity::Mythic => "Мифическое",
        }
    }

    fn color(&self) -> &'static str {
        match self {
            Rarity::Common => "⬜",
            Rarity::Uncommon => "🟩",
            Rarity::Rare => "🟦",
            Rarity::Epic => "🟪",
            Rarity::Legendary => "🟧",
            Rarity::Mythic => "🟥",
        }
    }

    fn weight(&self) -> i64 {
        match self {
            Rarity::Common => 1,
            Rarity::Uncommon => 2,
            Rarity::Rare => 3,
            Rarity::Epic => 4,
            Rarity::Legendary => 5,
            Rarity::Mythic => 6,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AchCategory {
    Progression,
    Skill,
    Streak,
    Economy,
    Special,
    Secret,
}

impl AchCategory {
    const ALL: [AchCategory; 6] = [
        AchCategory::Progression,
        AchCategory::Skill,
        AchCategory::Streak,
        AchCategory::Economy,
        AchCategory::Special,
        AchCategory::Secret,
    ];

    fn as_str(&self) -> &'static str {
        match self {
            AchCategory::Progression => "progression",
            AchCategory::Skill => "skill",
            AchCategory::Streak => "streak",
            AchCategory::Economy => "economy",
            AchCategory::Special => "special",
            AchCategory::Secret => "secret",
        }
    }

    fn from_str_opt(s: &str) -> Option<Self> {
        match s {
            "progression" => Some(AchCategory::Progression),
            "skill" => Some(AchCategory::Skill),
            "streak" => Some(AchCategory::Streak),
            "economy" => Some(AchCategory::Economy),
            "special" => Some(AchCategory::Special),
            "secret" => Some(AchCategory::Secret),
            _ => None,
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            AchCategory::Progression => "📈",
            AchCategory::Skill => "🎯",
            AchCategory::Streak => "🔥",
            AchCategory::Economy => "💰",
            AchCategory::Special => "✨",
            AchCategory::Secret => "🔮",
        }
    }

    fn label(&self) -> &'static str {
        match self {
            AchCategory::Progression => "Прогресс",
            AchCategory::Skill => "Мастерство",
            AchCategory::Streak => "Серии",
            AchCategory::Economy => "Экономика",
            AchCategory::Special => "Особые",
            AchCategory::Secret => "Тайные",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrashPlayerStats {
    pub user_id: i64,
    #[serde(default)]
    pub games_total: i64,
    #[serde(default)]
    pub games_won: i64,
    #[serde(default)]
    pub games_lost: i64,
    #[serde(default)]
    pub total_bet: i64,
    #[serde(default)]
    pub total_won: i64,
    #[serde(default)]
    pub total_lost: i64,
    #[serde(default)]
    pub best_multiplier: f64,
    #[serde(default)]
    pub best_win: i64,
    #[serde(default)]
    pub worst_loss: i64,
    #[serde(default)]
    pub biggest_bet: i64,
    #[serde(default)]
    pub streak_wins: i64,
    #[serde(default)]
    pub streak_losses: i64,
    #[serde(default)]
    pub current_streak: i64,
    #[serde(default = "default_none_str")]
    pub current_streak_type: String,
    #[serde(default)]
    pub last_loss_streak: i64,
    #[serde(default)]
    pub last_high_mult: f64,
    #[serde(default)]
    pub last_played: f64,
    #[serde(default)]
    pub achievements: Vec<String>,
    #[serde(default)]
    pub achievement_dates: HashMap<String, f64>,
    #[serde(default = "default_theme_str")]
    pub favorite_theme: String,
    #[serde(default)]
    pub themes_used: Vec<String>,
    #[serde(default)]
    pub auto_default: Option<f64>,
    #[serde(default)]
    pub reward_received: i64,
}

fn default_none_str() -> String {
    "none".to_string()
}

fn default_theme_str() -> String {
    "neon".to_string()
}

impl CrashPlayerStats {
    pub fn new(user_id: i64) -> Self {
        Self {
            user_id,
            games_total: 0,
            games_won: 0,
            games_lost: 0,
            total_bet: 0,
            total_won: 0,
            total_lost: 0,
            best_multiplier: 0.0,
            best_win: 0,
            worst_loss: 0,
            biggest_bet: 0,
            streak_wins: 0,
            streak_losses: 0,
            current_streak: 0,
            current_streak_type: "none".to_string(),
            last_loss_streak: 0,
            last_high_mult: 0.0,
            last_played: 0.0,
            achievements: Vec::new(),
            achievement_dates: HashMap::new(),
            favorite_theme: "neon".to_string(),
            themes_used: Vec::new(),
            auto_default: None,
            reward_received: 0,
        }
    }

    pub fn win_rate(&self) -> f64 {
        if self.games_total > 0 {
            (self.games_won as f64 / self.games_total as f64) * 100.0
        } else {
            0.0
        }
    }

    pub fn profit(&self) -> i64 {
        self.total_won - self.total_lost
    }

    pub fn avg_bet(&self) -> f64 {
        if self.games_total > 0 {
            self.total_bet as f64 / self.games_total as f64
        } else {
            0.0
        }
    }

    pub fn achievement_score(&self) -> i64 {
        self.achievements
            .iter()
            .filter_map(|c| find_achievement(c))
            .map(|a| a.rarity.weight() * 10)
            .sum()
    }
}

pub struct AchievementContext<'a> {
    pub stats: &'a CrashPlayerStats,
    pub bet: i64,
    pub multiplier: f64,
    pub duration: f64,
    pub net_profit: i64,
    pub is_win: bool,
    pub crash_point: f64,
    pub auto_used: bool,
    pub near_miss: bool,
    pub session_peak: f64,
}

pub struct AchievementDef {
    pub code: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub icon: &'static str,
    pub category: AchCategory,
    pub rarity: Rarity,
    pub reward: i64,
    pub hidden: bool,
    pub check: fn(&AchievementContext) -> bool,
    pub progress: fn(&CrashPlayerStats) -> f64,
}

fn safe_ratio(val: f64, target: f64) -> f64 {
    if target <= 0.0 {
        1.0
    } else {
        (val / target).clamp(0.0, 1.0)
    }
}

pub const ACHIEVEMENTS_LIST: &[AchievementDef] = &[
    // Progression
    AchievementDef {
        code: "first_flight",
        title: "Первый полет",
        description: "Сыграй свою первую партию",
        icon: "✈️",
        category: AchCategory::Progression,
        rarity: Rarity::Common,
        reward: 100,
        hidden: false,
        check: |c| c.stats.games_total >= 1,
        progress: |s| safe_ratio(s.games_total as f64, 1.0),
    },
    AchievementDef {
        code: "rookie_pilot",
        title: "Юный пилот",
        description: "Сыграй 10 партий",
        icon: "🛩️",
        category: AchCategory::Progression,
        rarity: Rarity::Common,
        reward: 500,
        hidden: false,
        check: |c| c.stats.games_total >= 10,
        progress: |s| safe_ratio(s.games_total as f64, 10.0),
    },
    AchievementDef {
        code: "experienced_pilot",
        title: "Опытный пилот",
        description: "Сыграй 50 партий",
        icon: "🛫",
        category: AchCategory::Progression,
        rarity: Rarity::Uncommon,
        reward: 2_500,
        hidden: false,
        check: |c| c.stats.games_total >= 50,
        progress: |s| safe_ratio(s.games_total as f64, 50.0),
    },
    AchievementDef {
        code: "marathon",
        title: "Марафонец",
        description: "Сыграй 100 партий",
        icon: "🏃",
        category: AchCategory::Progression,
        rarity: Rarity::Rare,
        reward: 7_500,
        hidden: false,
        check: |c| c.stats.games_total >= 100,
        progress: |s| safe_ratio(s.games_total as f64, 100.0),
    },
    AchievementDef {
        code: "veteran",
        title: "Ветеран",
        description: "Сыграй 500 партий",
        icon: "🎖️",
        category: AchCategory::Progression,
        rarity: Rarity::Epic,
        reward: 25_000,
        hidden: false,
        check: |c| c.stats.games_total >= 500,
        progress: |s| safe_ratio(s.games_total as f64, 500.0),
    },
    AchievementDef {
        code: "grandmaster",
        title: "Гроссмейстер неба",
        description: "Сыграй 1000 партий",
        icon: "🏅",
        category: AchCategory::Progression,
        rarity: Rarity::Legendary,
        reward: 100_000,
        hidden: false,
        check: |c| c.stats.games_total >= 1000,
        progress: |s| safe_ratio(s.games_total as f64, 1000.0),
    },
    AchievementDef {
        code: "immortal_aviator",
        title: "Бессмертный авиатор",
        description: "Сыграй 5000 партий",
        icon: "👑",
        category: AchCategory::Progression,
        rarity: Rarity::Mythic,
        reward: 1_000_000,
        hidden: false,
        check: |c| c.stats.games_total >= 5000,
        progress: |s| safe_ratio(s.games_total as f64, 5000.0),
    },
    // Skill
    AchievementDef {
        code: "first_win",
        title: "Первая победа",
        description: "Обналичь хотя бы раз",
        icon: "🥇",
        category: AchCategory::Skill,
        rarity: Rarity::Common,
        reward: 200,
        hidden: false,
        check: |c| c.is_win && c.stats.games_won >= 1,
        progress: |s| safe_ratio(s.games_won as f64, 1.0),
    },
    AchievementDef {
        code: "double_up",
        title: "Удвоение",
        description: "Обналичь на коэф. 2.00x+",
        icon: "✌️",
        category: AchCategory::Skill,
        rarity: Rarity::Common,
        reward: 300,
        hidden: false,
        check: |c| c.is_win && c.multiplier >= 2.0,
        progress: |s| safe_ratio(s.best_multiplier, 2.0),
    },
    AchievementDef {
        code: "lucky_five",
        title: "Высокий полет",
        description: "Обналичь на коэф. 5.00x+",
        icon: "🖐️",
        category: AchCategory::Skill,
        rarity: Rarity::Uncommon,
        reward: 1_000,
        hidden: false,
        check: |c| c.is_win && c.multiplier >= 5.0,
        progress: |s| safe_ratio(s.best_multiplier, 5.0),
    },
    AchievementDef {
        code: "lucky_seven",
        title: "Лаки-Севен",
        description: "Обналичь на коэф. 7.77x+",
        icon: "7️⃣",
        category: AchCategory::Skill,
        rarity: Rarity::Rare,
        reward: 5_000,
        hidden: false,
        check: |c| c.is_win && c.multiplier >= 7.77,
        progress: |s| safe_ratio(s.best_multiplier, 7.77),
    },
    AchievementDef {
        code: "to_the_moon",
        title: "На луну",
        description: "Обналичь на коэф. 25.00x+",
        icon: "🌙",
        category: AchCategory::Skill,
        rarity: Rarity::Epic,
        reward: 25_000,
        hidden: false,
        check: |c| c.is_win && c.multiplier >= 25.0,
        progress: |s| safe_ratio(s.best_multiplier, 25.0),
    },
    AchievementDef {
        code: "diamond_hands",
        title: "Алмазные руки",
        description: "Обналичь на коэф. 50.00x+",
        icon: "💎",
        category: AchCategory::Skill,
        rarity: Rarity::Legendary,
        reward: 75_000,
        hidden: false,
        check: |c| c.is_win && c.multiplier >= 50.0,
        progress: |s| safe_ratio(s.best_multiplier, 50.0),
    },
    AchievementDef {
        code: "godlike",
        title: "Богоподобный",
        description: "Обналичь на коэф. 100.00x+",
        icon: "👑",
        category: AchCategory::Skill,
        rarity: Rarity::Mythic,
        reward: 500_000,
        hidden: false,
        check: |c| c.is_win && c.multiplier >= 100.0,
        progress: |s| safe_ratio(s.best_multiplier, 100.0),
    },
    // Streaks
    AchievementDef {
        code: "three_in_row",
        title: "Триплет",
        description: "Выиграй 3 раза подряд",
        icon: "🎲",
        category: AchCategory::Streak,
        rarity: Rarity::Common,
        reward: 500,
        hidden: false,
        check: |c| c.stats.current_streak_type == "win" && c.stats.current_streak >= 3,
        progress: |s| safe_ratio(s.streak_wins as f64, 3.0),
    },
    AchievementDef {
        code: "five_combo",
        title: "Пятёрочка",
        description: "Выиграй 5 раз подряд",
        icon: "🖐️",
        category: AchCategory::Streak,
        rarity: Rarity::Uncommon,
        reward: 2_000,
        hidden: false,
        check: |c| c.stats.current_streak_type == "win" && c.stats.current_streak >= 5,
        progress: |s| safe_ratio(s.streak_wins as f64, 5.0),
    },
    AchievementDef {
        code: "ironman",
        title: "Железный",
        description: "Выиграй 10 раз подряд",
        icon: "🦾",
        category: AchCategory::Streak,
        rarity: Rarity::Epic,
        reward: 15_000,
        hidden: false,
        check: |c| c.stats.current_streak_type == "win" && c.stats.current_streak >= 10,
        progress: |s| safe_ratio(s.streak_wins as f64, 10.0),
    },
    AchievementDef {
        code: "unstoppable",
        title: "Неудержимый",
        description: "Выиграй 20 раз подряд",
        icon: "⚡",
        category: AchCategory::Streak,
        rarity: Rarity::Legendary,
        reward: 100_000,
        hidden: false,
        check: |c| c.stats.current_streak_type == "win" && c.stats.current_streak >= 20,
        progress: |s| safe_ratio(s.streak_wins as f64, 20.0),
    },
    AchievementDef {
        code: "phoenix",
        title: "Феникс",
        description: "Проиграй 10 раз подряд (не сдавайся)",
        icon: "🔥",
        category: AchCategory::Streak,
        rarity: Rarity::Rare,
        reward: 3_000,
        hidden: false,
        check: |c| c.stats.current_streak_type == "loss" && c.stats.current_streak >= 10,
        progress: |s| safe_ratio(s.streak_losses as f64, 10.0),
    },
    AchievementDef {
        code: "dark_phoenix",
        title: "Темный феникс",
        description: "Проиграй 20 раз подряд",
        icon: "🖤",
        category: AchCategory::Streak,
        rarity: Rarity::Epic,
        reward: 20_000,
        hidden: false,
        check: |c| c.stats.current_streak_type == "loss" && c.stats.current_streak >= 20,
        progress: |s| safe_ratio(s.streak_losses as f64, 20.0),
    },
    // Economy
    AchievementDef {
        code: "first_thousand",
        title: "Первая тысяча",
        description: "Накопи 1,000 сыр. оборота",
        icon: "💵",
        category: AchCategory::Economy,
        rarity: Rarity::Common,
        reward: 200,
        hidden: false,
        check: |c| c.stats.total_bet >= 1_000,
        progress: |s| safe_ratio(s.total_bet as f64, 1_000.0),
    },
    AchievementDef {
        code: "high_roller",
        title: "Хайроллер",
        description: "Сделай ставку 1,000,000+",
        icon: "💎",
        category: AchCategory::Economy,
        rarity: Rarity::Epic,
        reward: 50_000,
        hidden: false,
        check: |c| c.bet >= 1_000_000,
        progress: |s| safe_ratio(s.biggest_bet as f64, 1_000_000.0),
    },
    AchievementDef {
        code: "whale",
        title: "Кит",
        description: "Сделай ставку 10,000,000+",
        icon: "🐳",
        category: AchCategory::Economy,
        rarity: Rarity::Legendary,
        reward: 250_000,
        hidden: false,
        check: |c| c.bet >= 10_000_000,
        progress: |s| safe_ratio(s.biggest_bet as f64, 10_000_000.0),
    },
    AchievementDef {
        code: "millionaire",
        title: "Миллионер",
        description: "Выиграй 1,000,000+ за раз",
        icon: "💰",
        category: AchCategory::Economy,
        rarity: Rarity::Epic,
        reward: 100_000,
        hidden: false,
        check: |c| c.net_profit >= 1_000_000,
        progress: |s| safe_ratio(s.best_win as f64, 1_000_000.0),
    },
    AchievementDef {
        code: "tycoon",
        title: "Магнат",
        description: "Выиграй 10,000,000+ за раз",
        icon: "🏦",
        category: AchCategory::Economy,
        rarity: Rarity::Legendary,
        reward: 500_000,
        hidden: false,
        check: |c| c.net_profit >= 10_000_000,
        progress: |s| safe_ratio(s.best_win as f64, 10_000_000.0),
    },
    AchievementDef {
        code: "frugal",
        title: "Бережливый",
        description: "Совокупная прибыль 5,000,000+",
        icon: "🪙",
        category: AchCategory::Economy,
        rarity: Rarity::Rare,
        reward: 25_000,
        hidden: false,
        check: |c| (c.stats.total_won - c.stats.total_bet) >= 5_000_000,
        progress: |s| safe_ratio((s.total_won - s.total_bet).max(0) as f64, 5_000_000.0),
    },
    // Special
    AchievementDef {
        code: "speedrun",
        title: "Спидранер",
        description: "Обналичь меньше чем за 2 секунды",
        icon: "⚡",
        category: AchCategory::Special,
        rarity: Rarity::Rare,
        reward: 5_000,
        hidden: false,
        check: |c| c.is_win && c.duration > 0.0 && c.duration < 2.0,
        progress: |s| if s.achievements.iter().any(|a| a == "speedrun") { 1.0 } else { 0.0 },
    },
    AchievementDef {
        code: "patience",
        title: "Терпеливый",
        description: "Обналичь после 15 секунд полета",
        icon: "🧘",
        category: AchCategory::Special,
        rarity: Rarity::Rare,
        reward: 5_000,
        hidden: false,
        check: |c| c.is_win && c.duration >= 15.0,
        progress: |s| if s.achievements.iter().any(|a| a == "patience") { 1.0 } else { 0.0 },
    },
    AchievementDef {
        code: "automate",
        title: "Автоматизатор",
        description: "Обналичь через авто-cashout",
        icon: "🤖",
        category: AchCategory::Special,
        rarity: Rarity::Uncommon,
        reward: 1_000,
        hidden: false,
        check: |c| c.is_win && c.auto_used,
        progress: |s| if s.achievements.iter().any(|a| a == "automate") { 1.0 } else { 0.0 },
    },
    AchievementDef {
        code: "near_miss",
        title: "На волосок",
        description: "Обналичь в 0.10x от краша",
        icon: "😰",
        category: AchCategory::Special,
        rarity: Rarity::Epic,
        reward: 15_000,
        hidden: false,
        check: |c| c.is_win && c.near_miss,
        progress: |s| if s.achievements.iter().any(|a| a == "near_miss") { 1.0 } else { 0.0 },
    },
    AchievementDef {
        code: "lucky_dog",
        title: "Везунчик",
        description: "Выиграй с коэф. 3x+ при шансе мгновенного краша",
        icon: "🍀",
        category: AchCategory::Special,
        rarity: Rarity::Rare,
        reward: 4_000,
        hidden: false,
        check: |c| c.is_win && c.multiplier >= 3.0 && c.session_peak >= 3.0,
        progress: |s| if s.achievements.iter().any(|a| a == "lucky_dog") { 1.0 } else { 0.0 },
    },
    AchievementDef {
        code: "perfectionist",
        title: "Перфекционист",
        description: "Win-rate 70%+ при 50+ играх",
        icon: "🎯",
        category: AchCategory::Special,
        rarity: Rarity::Legendary,
        reward: 100_000,
        hidden: false,
        check: |c| c.stats.games_total >= 50 && c.stats.win_rate() >= 70.0,
        progress: |s| if s.games_total >= 50 { safe_ratio(s.win_rate(), 70.0) } else { 0.0 },
    },
    // Secret
    AchievementDef {
        code: "exact_1x",
        title: "Чудовищный краш",
        description: "Поймай мгновенный краш на 1.00x",
        icon: "💀",
        category: AchCategory::Secret,
        rarity: Rarity::Epic,
        reward: 10_000,
        hidden: true,
        check: |c| !c.is_win && c.crash_point <= 1.01,
        progress: |s| if s.achievements.iter().any(|a| a == "exact_1x") { 1.0 } else { 0.0 },
    },
    AchievementDef {
        code: "nightowl",
        title: "Ночная сова",
        description: "Сыграй между 00:00 и 05:00",
        icon: "🦉",
        category: AchCategory::Secret,
        rarity: Rarity::Uncommon,
        reward: 1_500,
        hidden: true,
        check: |_| (0..5).contains(&current_hour_msk()),
        progress: |s| if s.achievements.iter().any(|a| a == "nightowl") { 1.0 } else { 0.0 },
    },
    AchievementDef {
        code: "early_bird",
        title: "Ранняя пташка",
        description: "Сыграй между 05:00 и 08:00",
        icon: "🐦",
        category: AchCategory::Secret,
        rarity: Rarity::Uncommon,
        reward: 1_500,
        hidden: true,
        check: |_| (5..8).contains(&current_hour_msk()),
        progress: |s| if s.achievements.iter().any(|a| a == "early_bird") { 1.0 } else { 0.0 },
    },
    AchievementDef {
        code: "comeback",
        title: "Камбэк",
        description: "Победа после серии из 5+ проигрышей",
        icon: "🔄",
        category: AchCategory::Secret,
        rarity: Rarity::Rare,
        reward: 5_000,
        hidden: true,
        check: |c| c.is_win && c.stats.last_loss_streak >= 5,
        progress: |s| if s.achievements.iter().any(|a| a == "comeback") { 1.0 } else { 0.0 },
    },
    AchievementDef {
        code: "all_themes",
        title: "Коллекционер",
        description: "Поиграй на каждой из 8 тем",
        icon: "🎨",
        category: AchCategory::Secret,
        rarity: Rarity::Rare,
        reward: 7_500,
        hidden: true,
        check: |c| c.stats.themes_used.len() >= CrashTheme::ALL.len(),
        progress: |s| safe_ratio(s.themes_used.len() as f64, CrashTheme::ALL.len() as f64),
    },
    AchievementDef {
        code: "double_dip",
        title: "Удача в кубе",
        description: "Два хайролла подряд на 10x+",
        icon: "🎰",
        category: AchCategory::Secret,
        rarity: Rarity::Epic,
        reward: 20_000,
        hidden: true,
        check: |c| c.is_win && c.multiplier >= 10.0 && c.stats.last_high_mult >= 10.0,
        progress: |s| if s.achievements.iter().any(|a| a == "double_dip") { 1.0 } else { 0.0 },
    },
];

pub fn find_achievement(code: &str) -> Option<&'static AchievementDef> {
    ACHIEVEMENTS_LIST.iter().find(|a| a.code == code)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryItem {
    pub mult: f64,
    pub ts: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AchLogEntry {
    pub user_id: i64,
    pub code: String,
    pub ts: f64,
}

#[derive(Debug, Clone)]
pub struct CrashGameSession {
    pub game_id: String,
    pub chat_id: i64,
    pub user_id: i64,
    pub full_name: String,
    pub bet: i64,
    pub crash_point: f64,
    pub current_multiplier: f64,
    pub path_points: Vec<f64>,
    pub cashed_out: bool,
    pub started_at: f64,
    pub theme: CrashTheme,
    pub auto_cashout: Option<f64>,
    pub message_id: Option<i64>,
    pub finished: bool,
    pub near_miss: bool,
}

impl CrashGameSession {
    fn peak(&self) -> f64 {
        self.path_points
            .iter()
            .copied()
            .fold(1.0_f64, |acc, v| acc.max(v))
    }

    fn duration(&self) -> f64 {
        (now_secs() - self.started_at).max(0.0)
    }
}

struct CrashInner {
    stats: HashMap<i64, CrashPlayerStats>,
    history: VecDeque<HistoryItem>,
    ach_log: Vec<AchLogEntry>,
    dirty_stats: bool,
    dirty_ach: bool,
    dirty_history: bool,
}

pub struct CrashStore {
    data_dir: PathBuf,
    inner: Mutex<CrashInner>,
    pub active_games: dashmap::DashMap<String, CrashGameSession>,
    pub active_user_game: dashmap::DashMap<(i64, i64), String>,
}

impl CrashStore {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            inner: Mutex::new(CrashInner {
                stats: HashMap::new(),
                history: VecDeque::with_capacity(50),
                ach_log: Vec::new(),
                dirty_stats: false,
                dirty_ach: false,
                dirty_history: false,
            }),
            active_games: dashmap::DashMap::new(),
            active_user_game: dashmap::DashMap::new(),
        }
    }

    pub async fn load(&self) {
        let stats_path = self.data_dir.join("crash_stats.json");
        let hist_path = self.data_dir.join("crash_history.json");
        let ach_path = self.data_dir.join("crash_achievements.json");

        let stats_raw = tokio::fs::read_to_string(&stats_path).await.ok();
        let hist_raw = tokio::fs::read_to_string(&hist_path).await.ok();
        let ach_raw = tokio::fs::read_to_string(&ach_path).await.ok();

        let mut inner = self.inner.lock().await;
        if let Some(txt) = stats_raw {
            if let Ok(map) = serde_json::from_str::<HashMap<String, CrashPlayerStats>>(&txt) {
                for (k, mut st) in map {
                    if let Ok(uid) = k.parse::<i64>() {
                        st.user_id = uid;
                        inner.stats.insert(uid, st);
                    }
                }
            }
        }
        if let Some(txt) = hist_raw {
            if let Ok(list) = serde_json::from_str::<Vec<HistoryItem>>(&txt) {
                for item in list.into_iter().rev().take(50).collect::<Vec<_>>().into_iter().rev() {
                    inner.history.push_back(item);
                }
            }
        }
        if let Some(txt) = ach_raw {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                if let Some(arr) = v.get("log").cloned() {
                    if let Ok(entries) = serde_json::from_value::<Vec<AchLogEntry>>(arr) {
                        inner.ach_log = entries;
                    }
                }
            }
        }
    }

    pub async fn flush_all(&self) {
        let (stats_json, hist_json, ach_json) = {
            let mut inner = self.inner.lock().await;
            let s = if inner.dirty_stats {
                let txt = {
                    let map: HashMap<String, &CrashPlayerStats> = inner
                        .stats
                        .iter()
                        .map(|(uid, st)| (uid.to_string(), st))
                        .collect();
                    serde_json::to_string_pretty(&map).ok()
                };
                inner.dirty_stats = false;
                txt
            } else {
                None
            };
            let h = if inner.dirty_history {
                let txt = {
                    let list: Vec<&HistoryItem> = inner.history.iter().collect();
                    serde_json::to_string_pretty(&list).ok()
                };
                inner.dirty_history = false;
                txt
            } else {
                None
            };
            let a = if inner.dirty_ach {
                let tail_start = inner.ach_log.len().saturating_sub(1000);
                let payload = serde_json::json!({ "log": &inner.ach_log[tail_start..] });
                inner.dirty_ach = false;
                serde_json::to_string_pretty(&payload).ok()
            } else {
                None
            };
            (s, h, a)
        };

        if stats_json.is_some() || hist_json.is_some() || ach_json.is_some() {
            let _ = tokio::fs::create_dir_all(&self.data_dir).await;
        }
        if let Some(txt) = stats_json {
            let _ = tokio::fs::write(self.data_dir.join("crash_stats.json"), txt).await;
        }
        if let Some(txt) = hist_json {
            let _ = tokio::fs::write(self.data_dir.join("crash_history.json"), txt).await;
        }
        if let Some(txt) = ach_json {
            let _ = tokio::fs::write(self.data_dir.join("crash_achievements.json"), txt).await;
        }
    }
}

pub fn evaluate_achievements_for_player(
    st: &mut CrashPlayerStats,
    ach_log: &mut Vec<AchLogEntry>,
    ctx_template: &AchievementContext,
) -> (Vec<&'static str>, i64) {
    let mut already: HashSet<String> = st.achievements.iter().cloned().collect();
    let mut unlocked = Vec::new();
    let mut reward = 0_i64;
    let now = now_secs();

    for ach in ACHIEVEMENTS_LIST {
        if already.contains(ach.code) {
            continue;
        }
        let ctx = AchievementContext {
            stats: st,
            bet: ctx_template.bet,
            multiplier: ctx_template.multiplier,
            duration: ctx_template.duration,
            net_profit: ctx_template.net_profit,
            is_win: ctx_template.is_win,
            crash_point: ctx_template.crash_point,
            auto_used: ctx_template.auto_used,
            near_miss: ctx_template.near_miss,
            session_peak: ctx_template.session_peak,
        };
        if (ach.check)(&ctx) {
            st.achievements.push(ach.code.to_string());
            st.achievement_dates.insert(ach.code.to_string(), now);
            already.insert(ach.code.to_string());
            unlocked.push(ach.code);
            reward += ach.reward;
            ach_log.push(AchLogEntry {
                user_id: st.user_id,
                code: ach.code.to_string(),
                ts: now,
            });
        }
    }
    (unlocked, reward)
}

async fn history_snapshot(store: &CrashStore) -> (f64, String, Vec<f64>) {
    let inner = store.inner.lock().await;
    let avg = if inner.history.is_empty() {
        0.0
    } else {
        inner.history.iter().map(|i| i.mult).sum::<f64>() / inner.history.len() as f64
    };
    let tail15: Vec<f64> = inner
        .history
        .iter()
        .rev()
        .take(15)
        .map(|i| i.mult)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let badges = if tail15.is_empty() {
        "—".to_string()
    } else {
        tail15
            .iter()
            .map(|&m| {
                if m >= 10.0 {
                    format!("🟣{m:.2}x")
                } else if m >= 2.0 {
                    format!("🟢{m:.2}x")
                } else {
                    format!("🔴{m:.2}x")
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let last25: Vec<f64> = inner
        .history
        .iter()
        .rev()
        .take(25)
        .map(|i| i.mult)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    (avg, badges, last25)
}

async fn get_player_prefs(store: &CrashStore, user_id: i64) -> (CrashTheme, Option<f64>) {
    let mut inner = store.inner.lock().await;
    let st = inner
        .stats
        .entry(user_id)
        .or_insert_with(|| CrashPlayerStats::new(user_id));
    let theme = CrashTheme::from_str_opt(&st.favorite_theme).unwrap_or(CrashTheme::Neon);
    (theme, st.auto_default)
}

async fn generate_crash_point(state: &AppState) -> f64 {
    let chance = state
        .chances
        .get_game_chance(&state.config, &state.db, &state.cache, "crash")
        .await;
    let inst_chance = if chance == -1 {
        INSTANT_CRASH_CHANCE
    } else {
        100 - chance
    };
    let mut rng = rand::thread_rng();
    if rng.gen_range(1..=100) <= inst_chance {
        return 1.00;
    }
    let u: f64 = rng.gen();
    let val: f64 = if u < 0.5 {
        rng.gen_range(1.01..=2.00)
    } else if u < 0.8 {
        rng.gen_range(2.00..=5.00)
    } else if u < 0.95 {
        rng.gen_range(5.00..=15.00)
    } else {
        rng.gen_range(15.00..=100.00)
    };
    (val * 100.0).round() / 100.0
}

fn pre_game_keyboard(bet: i64) -> InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button("🎨 Тема", format!("crash_theme_menu_{bet}"))
        .button("🤖 Авто-cashout", format!("crash_auto_menu_{bet}"))
        .button("🚀 ВЗЛЕТЕТЬ!", format!("cas_conf_crash_{bet}"))
        .button("❌ Отмена", "crash_cancel")
        .adjust_rows(&[2, 1, 1])
        .as_markup()
}

fn crash_keyboard(game_id: &str, current_mult: f64, auto: Option<f64>) -> InlineKeyboardMarkup {
    let mut b = InlineKeyboardBuilder::new().button(
        format!("💰 ОБНАЛИЧИТЬ × {current_mult:.2}"),
        format!("crash_cashout_{game_id}"),
    );
    if let Some(a) = auto {
        b = b.button(
            format!("🤖 Авто: {a:.2}x · отключить"),
            format!("crash_auto_off_{game_id}"),
        );
    }
    b.adjust(1).as_markup()
}

fn replay_keyboard(bet: i64) -> InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button(
            format!("🔁 Повтор ({})", format_amount(bet)),
            format!("crash_replay_{bet}"),
        )
        .button("× 2", format!("crash_replay_{}", bet.saturating_mul(2)))
        .button("📊 Статистика", "crash_my_stats")
        .button("🏅 Достижения", "crash_ach_0")
        .button("📜 История", "crash_history")
        .adjust_rows(&[2, 2, 1])
        .as_markup()
}

fn format_pre_game(
    bet: i64,
    theme: CrashTheme,
    auto: Option<f64>,
    full_name: &str,
    avg: f64,
    badges: &str,
) -> String {
    let auto_text = match auto {
        Some(a) => format!("<b>× {a:.2}</b>"),
        None => "<i>выключен</i>".to_string(),
    };
    format!(
        "✈️ <b>КРАШ-АВИАТОР · Подготовка к полету</b> ✈️\n{SEP}\n\
         👤 Пилот: <b>{full_name}</b>\n\
         💰 Ставка: <b>{}</b> сыр.\n\
         🎨 Тема: <b>{}</b>\n\
         🤖 Авто-cashout: {auto_text}\n{SEP}\n\
         📈 Среднее за сессию: <b>{avg:.2}x</b>\n\
         🕘 Последние полеты:\n<code>{badges}</code>\n{SEP}\n\
         Готов? Нажми <b>🚀 ВЗЛЕТЕТЬ!</b>",
        format_amount(bet),
        theme.title()
    )
}

fn format_inflight(s: &CrashGameSession) -> String {
    let auto_txt = match s.auto_cashout {
        Some(a) => format!("<b>×{a:.2}</b>"),
        None => "<i>—</i>".to_string(),
    };
    let potential = (s.bet as f64 * s.current_multiplier) as i64;
    format!(
        "🚀 <b>В ПОЛЕТЕ · {:.2}x</b>\n\
         👤 {}\n\
         💰 Ставка: <b>{}</b> сыр.\n\
         📈 Потенциал: <b>{}</b>\n\
         ⏱ Время: <b>{:.1}с</b>\n\
         🎯 Авто: {auto_txt}\n{SEP}\n\
         👉 Жми ОБНАЛИЧИТЬ пока не поздно!",
        s.current_multiplier,
        s.full_name,
        format_amount(s.bet),
        format_amount(potential),
        s.duration()
    )
}

pub async fn cmd_crash(state: &AppState, bot: &BotClient, message: &Message, args: &str) {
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
    if data
        .get("is_banned")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return;
    }
    let active =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data))
            .await;
    if active.iter().any(|d| d == "gonorrhea") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Гонорея</b>: Пилоты самолета отказываются сажать тебя на борт. Лечись!",
            )
            .await;
        return;
    }

    let token = args.split_whitespace().next().unwrap_or("");
    if token.is_empty() {
        let mut b = InlineKeyboardBuilder::new();
        for &preset in PRESET_BETS {
            b = b.button(
                format!("💵 {}", format_amount(preset)),
                format!("crash_preset_{preset}"),
            );
        }
        let _ = bot
            .send_message(
                SendMessageParams::new(
                    chat_id,
                    "💡 <b>Укажи ставку</b>: <code>/crash 1000</code>\nИли выбери из пресетов ниже:",
                )
                .markup(Some(b.adjust(2).as_markup())),
            )
            .await;
        return;
    }

    let Ok(bet) = token.parse::<i64>() else {
        let _ = bot
            .send_html(
                chat_id,
                format!("Ставка должна быть числом от {MIN_BET} до 50,000,000 сыроежек."),
            )
            .await;
        return;
    };
    if !(MIN_BET..=MAX_BET).contains(&bet) {
        let _ = bot
            .send_html(
                chat_id,
                format!("Ставка должна быть числом от {MIN_BET} до 50,000,000 сыроежек."),
            )
            .await;
        return;
    }

    let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if (bal as i128) - (bet as i128) < (CREDIT_LIMIT as i128) {
        let _ = bot
            .send_html(
                chat_id,
                "Ваш кредитный лимит (-5000) исчерпан. Пополните баланс.",
            )
            .await;
        return;
    }

    let (theme, auto) = get_player_prefs(&state.crash_store, user_id).await;
    let (avg, badges, _) = history_snapshot(&state.crash_store).await;
    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format_pre_game(bet, theme, auto, &full_name, avg, &badges),
            )
            .markup(Some(pre_game_keyboard(bet))),
        )
        .await;
}

pub async fn cb_crash_preset(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else { return };
    let Some(bet) = cb
        .data
        .as_deref()
        .and_then(|d| d.split('_').nth(2))
        .and_then(|s| s.parse::<i64>().ok())
    else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let full_name = escape_html(&cb.from.full_name());
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    else {
        return;
    };
    let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if (bal as i128) - (bet as i128) < (CREDIT_LIMIT as i128) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Кредитный лимит исчерпан!"), true)
            .await;
        return;
    }
    let (theme, auto) = get_player_prefs(&state.crash_store, user_id).await;
    let (avg, badges, _) = history_snapshot(&state.crash_store).await;
    let _ = bot
        .edit_message_text(
            EditMessageTextParams::new(
                chat_id,
                msg.message_id,
                format_pre_game(bet, theme, auto, &full_name, avg, &badges),
            )
            .markup(Some(pre_game_keyboard(bet))),
        )
        .await;
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cb_crash_simple_nav(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let full_name = escape_html(&cb.from.full_name());

    if data == "crash_cancel" {
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let _ = bot
            .answer_callback_query(&cb.id, Some("Отменено."), false)
            .await;
        return;
    }
    if data == "crash_close" {
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    if data == "crash_noop" {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    if data.starts_with("crash_theme_menu_") {
        let Some(bet) = data.split('_').nth(3).and_then(|s| s.parse::<i64>().ok()) else {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        };
        let mut b = InlineKeyboardBuilder::new();
        for theme in CrashTheme::ALL {
            b = b.button(
                format!("🎨 {}", theme.title()),
                format!("crash_theme_set_{}_{bet}", theme.as_str()),
            );
        }
        let mut markup = b.adjust(2).as_markup();
        markup.inline_keyboard.push(vec![InlineKeyboardButton {
            text: "↩️ Назад".into(),
            callback_data: Some(format!("crash_back_{bet}")),
            url: None,
            web_app: None,
        }]);
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    "🎨 <b>Выбери визуальную тему</b>:",
                )
                .markup(Some(markup)),
            )
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    if data.starts_with("crash_theme_set_") {
        let parts: Vec<&str> = data.split('_').collect();
        if let (Some(theme), Some(bet)) = (
            parts.get(3).and_then(|s| CrashTheme::from_str_opt(s)),
            parts.get(4).and_then(|s| s.parse::<i64>().ok()),
        ) {
            let auto = {
                let mut inner = state.crash_store.inner.lock().await;
                let auto_val = {
                    let st = inner
                        .stats
                        .entry(user_id)
                        .or_insert_with(|| CrashPlayerStats::new(user_id));
                    st.favorite_theme = theme.as_str().to_string();
                    if !st.themes_used.iter().any(|t| t == theme.as_str()) {
                        st.themes_used.push(theme.as_str().to_string());
                    }
                    st.auto_default
                };
                inner.dirty_stats = true;
                auto_val
            };
            let (avg, badges, _) = history_snapshot(&state.crash_store).await;
            let _ = bot
                .edit_message_text(
                    EditMessageTextParams::new(
                        chat_id,
                        msg.message_id,
                        format_pre_game(bet, theme, auto, &full_name, avg, &badges),
                    )
                    .markup(Some(pre_game_keyboard(bet))),
                )
                .await;
            let _ = bot
                .answer_callback_query(&cb.id, Some(&format!("Тема: {}", theme.as_str())), false)
                .await;
        } else {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        return;
    }
    if data.starts_with("crash_theme_pref_") {
        let raw = data.strip_prefix("crash_theme_pref_").unwrap_or("");
        if let Some(theme) = CrashTheme::from_str_opt(raw) {
            {
                let mut inner = state.crash_store.inner.lock().await;
                let st = inner
                    .stats
                    .entry(user_id)
                    .or_insert_with(|| CrashPlayerStats::new(user_id));
                st.favorite_theme = theme.as_str().to_string();
                if !st.themes_used.iter().any(|t| t == theme.as_str()) {
                    st.themes_used.push(theme.as_str().to_string());
                }
                inner.dirty_stats = true;
            }
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    format!("✅ Тема сохранена: <b>{}</b>", theme.title()),
                ))
                .await;
            let _ = bot
                .answer_callback_query(&cb.id, Some("Сохранено."), false)
                .await;
        } else {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        return;
    }
    if data.starts_with("crash_auto_menu_") {
        let Some(bet) = data.split('_').nth(3).and_then(|s| s.parse::<i64>().ok()) else {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        };
        let mut b = InlineKeyboardBuilder::new();
        for &p in AUTO_PRESETS {
            b = b.button(format!("× {p:.1}"), format!("crash_auto_set_{p}_{bet}"));
        }
        let mut markup = b.adjust(3).as_markup();
        markup.inline_keyboard.push(vec![InlineKeyboardButton {
            text: "🚫 Отключить".into(),
            callback_data: Some(format!("crash_auto_set_0_{bet}")),
            url: None,
            web_app: None,
        }]);
        markup.inline_keyboard.push(vec![InlineKeyboardButton {
            text: "↩️ Назад".into(),
            callback_data: Some(format!("crash_back_{bet}")),
            url: None,
            web_app: None,
        }]);
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    "🤖 <b>Авто-cashout</b> — выбери множитель, на котором система автоматически обналичит ставку:",
                )
                .markup(Some(markup)),
            )
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    if data.starts_with("crash_auto_set_") {
        let parts: Vec<&str> = data.split('_').collect();
        if let (Some(val), Some(bet)) = (
            parts.get(3).and_then(|s| s.parse::<f64>().ok()),
            parts.get(4).and_then(|s| s.parse::<i64>().ok()),
        ) {
            let auto_opt = if val > 1.0 { Some(val) } else { None };
            let theme = {
                let mut inner = state.crash_store.inner.lock().await;
                let fav_str = {
                    let st = inner
                        .stats
                        .entry(user_id)
                        .or_insert_with(|| CrashPlayerStats::new(user_id));
                    st.auto_default = auto_opt;
                    st.favorite_theme.clone()
                };
                inner.dirty_stats = true;
                CrashTheme::from_str_opt(&fav_str).unwrap_or(CrashTheme::Neon)
            };
            let (avg, badges, _) = history_snapshot(&state.crash_store).await;
            let _ = bot
                .edit_message_text(
                    EditMessageTextParams::new(
                        chat_id,
                        msg.message_id,
                        format_pre_game(bet, theme, auto_opt, &full_name, avg, &badges),
                    )
                    .markup(Some(pre_game_keyboard(bet))),
                )
                .await;
            let _ = bot
                .answer_callback_query(&cb.id, Some("Сохранено."), false)
                .await;
        } else {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        return;
    }
    if data.starts_with("crash_back_") {
        let Some(bet) = data.split('_').nth(2).and_then(|s| s.parse::<i64>().ok()) else {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        };
        let (theme, auto) = get_player_prefs(&state.crash_store, user_id).await;
        let (avg, badges, _) = history_snapshot(&state.crash_store).await;
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    format_pre_game(bet, theme, auto, &full_name, avg, &badges),
                )
                .markup(Some(pre_game_keyboard(bet))),
            )
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    if data.starts_with("crash_replay_") {
        let Some(bet) = data.split('_').nth(2).and_then(|s| s.parse::<i64>().ok()) else {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        };
        let Ok(udata) = state
            .user_mgr
            .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
            .await
        else {
            return;
        };
        if udata
            .get("is_banned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⛔ Вы заблокированы."), true)
                .await;
            return;
        }
        let bal = udata.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        if bal - bet < CREDIT_LIMIT {
            let _ = bot
                .answer_callback_query(&cb.id, Some("💳 Недостаточно средств."), true)
                .await;
            return;
        }
        if !(MIN_BET..=MAX_BET).contains(&bet) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Ставка вне диапазона."), true)
                .await;
            return;
        }
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let (theme, auto) = get_player_prefs(&state.crash_store, user_id).await;
        let (avg, badges, _) = history_snapshot(&state.crash_store).await;
        let _ = bot
            .send_message(
                SendMessageParams::new(
                    chat_id,
                    format_pre_game(bet, theme, auto, &full_name, avg, &badges),
                )
                .markup(Some(pre_game_keyboard(bet))),
            )
            .await;
        let _ = bot
            .answer_callback_query(&cb.id, Some("🔁 Поехали!"), false)
            .await;
    }
}

pub async fn cb_crash_confirm(state: &Arc<AppState>, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else { return };
    let parts: Vec<&str> = cb.data.as_deref().unwrap_or("").split('_').collect();
    let Some(bet) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    };
    if let Some(owner_id) = parts.get(4).and_then(|s| s.parse::<i64>().ok()) {
        if cb.from.id != owner_id {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⛔ Это не ваша ставка!"), true)
                .await;
            return;
        }
    }
    if !(MIN_BET..=MAX_BET).contains(&bet) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Некорректная ставка."), true)
            .await;
        return;
    }
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let msg_id = msg.message_id;

    if !state.confirm_locks.try_acquire(chat_id, msg_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ваша ставка уже обрабатывается..."), true)
            .await;
        return;
    }

    let full_name = escape_html(&cb.from.full_name());
    let Ok(udata) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    else {
        state.confirm_locks.release(chat_id, msg_id);
        return;
    };
    if udata.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        state.confirm_locks.release(chat_id, msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("🚫 Вы заблокированы."), true)
            .await;
        return;
    }
    let active =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&udata))
            .await;
    if active.iter().any(|d| d == "gonorrhea") {
        state.confirm_locks.release(chat_id, msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("🦠 Пилоты отказываются сажать вас! Лечитесь."), true)
            .await;
        return;
    }

    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, user_id, -bet, Some(CREDIT_LIMIT))
            .await,
        Ok(Some(_))
    ) {
        state.confirm_locks.release(chat_id, msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("Недостаточно средств!"), true)
            .await;
        return;
    }

    let _ = bot.delete_message(chat_id, msg_id).await;
    let (theme, auto) = get_player_prefs(&state.crash_store, user_id).await;
    let crash_point = generate_crash_point(state).await;
    let now = now_secs();
    let ms = (now * 1000.0) as i64;
    let game_id = format!("{chat_id}_{user_id}_{ms}");

    let session = CrashGameSession {
        game_id: game_id.clone(),
        chat_id,
        user_id,
        full_name: full_name.clone(),
        bet,
        crash_point,
        current_multiplier: 1.00,
        path_points: vec![1.00],
        cashed_out: false,
        started_at: now,
        theme,
        auto_cashout: auto,
        message_id: None,
        finished: false,
        near_miss: false,
    };

    let render_req = RenderRequest {
        theme,
        path: vec![1.00],
        current_multiplier: 1.00,
        status: "ВЗЛЕТ".to_string(),
        footer: format!("Ставка: {} · {}", format_amount(bet), full_name),
        crashed: false,
        cashed_out: false,
        summary: false,
    };
    let caption = format_inflight(&session);
    let kb = crash_keyboard(&game_id, 1.00, auto);

    state.crash_store.active_games.insert(game_id.clone(), session);
    state
        .crash_store
        .active_user_game
        .insert((chat_id, user_id), game_id.clone());

    let png_res = tokio::task::spawn_blocking(move || render_crash_chart_png(&render_req)).await;
    let sent_msg = match png_res {
        Ok(Ok(bytes)) => match bot
            .send_photo(chat_id, "crash.png", Bytes::from(bytes), Some(&caption), Some(&kb))
            .await
        {
            Ok(m) => Some(m),
            Err(_) => bot
                .send_message(SendMessageParams::new(chat_id, &caption).markup(Some(kb.clone())))
                .await
                .ok(),
        },
        _ => bot
            .send_message(SendMessageParams::new(chat_id, &caption).markup(Some(kb)))
            .await
            .ok(),
    };

    if let Some(m) = sent_msg {
        if let Some(mut s) = state.crash_store.active_games.get_mut(&game_id) {
            s.message_id = Some(m.message_id);
        }
        let st_clone = Arc::clone(state);
        let gid_clone = game_id.clone();
        let fly_mid = m.message_id;
        tokio::spawn(async move {
            run_crash_loop(st_clone, gid_clone, chat_id, fly_mid).await;
        });
    } else {
        state.crash_store.active_games.remove(&game_id);
        state.crash_store.active_user_game.remove(&(chat_id, user_id));
        let _ = state.user_mgr.update_user_balance(chat_id, user_id, bet, None).await;
    }

    state.confirm_locks.release(chat_id, msg_id);
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

async fn run_crash_loop(state: Arc<AppState>, game_id: String, chat_id: i64, message_id: i64) {
    for step in 1..MAX_FLIGHT_STEPS {
        let Some(snap) = state
            .crash_store
            .active_games
            .get(&game_id)
            .map(|s| s.clone())
        else {
            return;
        };
        if snap.cashed_out || snap.finished {
            return;
        }

        let current_mult = multiplier_at_step(step);
        let crash_pt = snap.crash_point;

        if let Some(auto) = snap.auto_cashout {
            if current_mult >= auto && current_mult < crash_pt {
                let cash_mult = ((auto.min(current_mult)) * 100.0).round() / 100.0;
                if let Some(mut s) = state.crash_store.active_games.get_mut(&game_id) {
                    s.current_multiplier = cash_mult;
                    if crash_pt - cash_mult <= 0.10 {
                        s.near_miss = true;
                    }
                    s.path_points.push(cash_mult);
                }
                finish_cashout(&state, &game_id, message_id, true, false).await;
                return;
            }
        }

        if current_mult >= crash_pt {
            if let Some(mut s) = state.crash_store.active_games.get_mut(&game_id) {
                s.current_multiplier = crash_pt;
                s.path_points.push(crash_pt);
            }
            finish_crash(&state, &game_id, message_id).await;
            return;
        }

        let (render_req, caption, kb) = {
            let Some(mut s) = state.crash_store.active_games.get_mut(&game_id) else {
                return;
            };
            if s.cashed_out || s.finished {
                return;
            }
            s.current_multiplier = current_mult;
            s.path_points.push(current_mult);
            let req = RenderRequest {
                theme: s.theme,
                path: s.path_points.clone(),
                current_multiplier: current_mult,
                status: "В ПОЛЕТЕ".to_string(),
                footer: format!("Ставка: {} · {}", format_amount(s.bet), s.full_name),
                crashed: false,
                cashed_out: false,
                summary: false,
            };
            (
                req,
                format_inflight(&s),
                crash_keyboard(&game_id, current_mult, s.auto_cashout),
            )
        };

        if let Ok(Ok(bytes)) =
            tokio::task::spawn_blocking(move || render_crash_chart_png(&render_req)).await
        {
            let _ = state
                .bot
                .edit_message_media_photo(
                    chat_id,
                    message_id,
                    "crash.png",
                    Bytes::from(bytes),
                    Some(&caption),
                    Some(&kb),
                )
                .await;
        }

        tokio::time::sleep(Duration::from_millis(FRAME_DELAY_MS)).await;
    }

    finish_cashout(&state, &game_id, message_id, true, true).await;
}

async fn finish_crash(state: &AppState, game_id: &str, message_id: i64) {
    let Some((_, mut session)) = state.crash_store.active_games.remove(game_id) else {
        return;
    };
    if session.cashed_out || session.finished {
        return;
    }
    session.finished = true;
    state
        .crash_store
        .active_user_game
        .remove(&(session.chat_id, session.user_id));

    let (unlocked, reward) = {
        let mut inner = state.crash_store.inner.lock().await;
        inner.history.push_back(HistoryItem {
            mult: ((session.crash_point * 100.0).round() / 100.0),
            ts: now_secs(),
        });
        while inner.history.len() > 50 {
            inner.history.pop_front();
        }
        inner.dirty_history = true;

        let mut st = inner
            .stats
            .remove(&session.user_id)
            .unwrap_or_else(|| CrashPlayerStats::new(session.user_id));
        st.games_total += 1;
        st.games_lost += 1;
        st.total_bet += session.bet;
        st.total_lost += session.bet;
        if session.bet > st.worst_loss {
            st.worst_loss = session.bet;
        }
        if session.bet > st.biggest_bet {
            st.biggest_bet = session.bet;
        }
        if st.current_streak_type == "loss" {
            st.current_streak += 1;
        } else {
            st.current_streak = 1;
            st.current_streak_type = "loss".to_string();
        }
        if st.current_streak > st.streak_losses {
            st.streak_losses = st.current_streak;
        }
        st.last_played = now_secs();
        if !st.themes_used.iter().any(|t| t == session.theme.as_str()) {
            st.themes_used.push(session.theme.as_str().to_string());
        }
        st.last_high_mult = 0.0;

        let st_snap = st.clone();
        let ctx = AchievementContext {
            stats: &st_snap,
            bet: session.bet,
            multiplier: 0.0,
            duration: session.duration(),
            net_profit: -session.bet,
            is_win: false,
            crash_point: session.crash_point,
            auto_used: false,
            near_miss: false,
            session_peak: session.peak(),
        };
        let (un, rew) = evaluate_achievements_for_player(&mut st, &mut inner.ach_log, &ctx);
        if rew > 0 {
            st.reward_received += rew;
            inner.dirty_ach = true;
        }
        inner.stats.insert(session.user_id, st);
        inner.dirty_stats = true;
        (un, rew)
    };

    state.crash_store.flush_all().await;
    let (_, badges, _) = history_snapshot(&state.crash_store).await;
    let caption = format!(
        "💥 <b>КРАШ · {:.2}x</b>\n\
         👤 {}\n\
         💸 Потеряно: <b>-{}</b> сыр.\n\
         ⏱ Длительность: <b>{:.1}с</b>\n{SEP}\n\
         🕘 Последние полеты:\n<code>{badges}</code>",
        session.crash_point,
        session.full_name,
        format_amount(session.bet),
        session.duration()
    );
    let kb = replay_keyboard(session.bet);
    let render_req = RenderRequest {
        theme: session.theme,
        path: session.path_points.clone(),
        current_multiplier: session.current_multiplier,
        status: "КРАШ".to_string(),
        footer: format!("Потеря: -{} сыр.", format_amount(session.bet)),
        crashed: true,
        cashed_out: false,
        summary: true,
    };
    if let Ok(Ok(bytes)) =
        tokio::task::spawn_blocking(move || render_crash_chart_png(&render_req)).await
    {
        let _ = state
            .bot
            .edit_message_media_photo(
                session.chat_id,
                message_id,
                "crash.png",
                Bytes::from(bytes),
                Some(&caption),
                Some(&kb),
            )
            .await;
    }
    announce_achievements(state, session.chat_id, session.user_id, &unlocked, reward).await;
}

async fn finish_cashout(
    state: &AppState,
    game_id: &str,
    message_id: i64,
    auto: bool,
    forced: bool,
) {
    let Some((_, mut session)) = state.crash_store.active_games.remove(game_id) else {
        return;
    };
    if session.cashed_out || session.finished {
        return;
    }
    session.cashed_out = true;
    session.finished = true;
    state
        .crash_store
        .active_user_game
        .remove(&(session.chat_id, session.user_id));

    if !session.near_miss && session.crash_point - session.current_multiplier <= 0.10 {
        session.near_miss = true;
    }

    let win_amount = (session.bet as f64 * session.current_multiplier) as i64;
    let _ = state
        .user_mgr
        .update_user_balance(session.chat_id, session.user_id, win_amount, None)
        .await;

    let (unlocked, reward) = {
        let mut inner = state.crash_store.inner.lock().await;
        inner.history.push_back(HistoryItem {
            mult: ((session.current_multiplier * 100.0).round() / 100.0),
            ts: now_secs(),
        });
        while inner.history.len() > 50 {
            inner.history.pop_front();
        }
        inner.dirty_history = true;

        let mut st = inner
            .stats
            .remove(&session.user_id)
            .unwrap_or_else(|| CrashPlayerStats::new(session.user_id));
        let mult = session.current_multiplier;
        let dur = session.duration();
        let net = win_amount - session.bet;
        st.games_total += 1;
        st.games_won += 1;
        st.total_bet += session.bet;
        st.total_won += win_amount;
        if mult > st.best_multiplier {
            st.best_multiplier = mult;
        }
        if net > st.best_win {
            st.best_win = net;
        }
        if session.bet > st.biggest_bet {
            st.biggest_bet = session.bet;
        }
        if st.current_streak_type == "win" {
            st.current_streak += 1;
        } else {
            if st.current_streak_type == "loss" {
                st.last_loss_streak = st.current_streak;
            }
            st.current_streak = 1;
            st.current_streak_type = "win".to_string();
        }
        if st.current_streak > st.streak_wins {
            st.streak_wins = st.current_streak;
        }
        st.last_played = now_secs();
        if !st.themes_used.iter().any(|t| t == session.theme.as_str()) {
            st.themes_used.push(session.theme.as_str().to_string());
        }

        let st_snap = st.clone();
        let ctx = AchievementContext {
            stats: &st_snap,
            bet: session.bet,
            multiplier: mult,
            duration: dur,
            net_profit: net,
            is_win: true,
            crash_point: session.crash_point,
            auto_used: session.auto_cashout.is_some_and(|a| mult >= a),
            near_miss: session.near_miss,
            session_peak: session.peak(),
        };
        let (un, rew) = evaluate_achievements_for_player(&mut st, &mut inner.ach_log, &ctx);
        if rew > 0 {
            st.reward_received += rew;
            inner.dirty_ach = true;
        }
        st.last_high_mult = if mult >= 10.0 { mult } else { 0.0 };
        inner.stats.insert(session.user_id, st);
        inner.dirty_stats = true;
        (un, rew)
    };

    state.crash_store.flush_all().await;
    let (_, badges, _) = history_snapshot(&state.crash_store).await;
    let net = win_amount - session.bet;
    let mut caption = format!(
        "🎉 <b>ОБНАЛИЧЕНО · {:.2}x</b>\n\
         👤 {}\n\
         💰 Ставка: <b>{}</b> сыр.\n\
         ✨ Чистая прибыль: <b>+{}</b> сыр.\n\
         💎 Всего получено: <b>{}</b> сыр.\n\
         ⏱ Время полета: <b>{:.1}с</b>\n{SEP}\n\
         🕘 Последние полеты:\n<code>{badges}</code>",
        session.current_multiplier,
        session.full_name,
        format_amount(session.bet),
        format_amount(net),
        format_amount(win_amount),
        session.duration()
    );
    if auto {
        let prefix = if forced {
            "🛬 ФОРСИРОВАННЫЙ CASHOUT"
        } else {
            "🛬 АВТО-CASHOUT"
        };
        caption = format!("{prefix}\n\n{caption}");
    }
    let kb = replay_keyboard(session.bet);
    let render_req = RenderRequest {
        theme: session.theme,
        path: session.path_points.clone(),
        current_multiplier: session.current_multiplier,
        status: "ОБНАЛИЧЕНО".to_string(),
        footer: format!("Чистая прибыль: +{} сыр.", format_amount(net)),
        crashed: false,
        cashed_out: true,
        summary: true,
    };
    if let Ok(Ok(bytes)) =
        tokio::task::spawn_blocking(move || render_crash_chart_png(&render_req)).await
    {
        let _ = state
            .bot
            .edit_message_media_photo(
                session.chat_id,
                message_id,
                "crash.png",
                Bytes::from(bytes),
                Some(&caption),
                Some(&kb),
            )
            .await;
    }
    announce_achievements(state, session.chat_id, session.user_id, &unlocked, reward).await;
}

async fn announce_achievements(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    codes: &[&str],
    reward: i64,
) {
    if codes.is_empty() {
        return;
    }
    if reward > 0 {
        let _ = state
            .user_mgr
            .update_user_balance(chat_id, user_id, reward, None)
            .await;
    }
    let mut lines = vec![
        "✨ <b>НОВЫЕ ДОСТИЖЕНИЯ!</b> ✨".to_string(),
        SEP.to_string(),
    ];
    for c in codes {
        if let Some(ach) = find_achievement(c) {
            lines.push(format!(
                "{} {} <b>{}</b>\n   <i>{}</i>\n   💎 <b>{}</b> · 🪙 +{} сыр.",
                ach.rarity.color(),
                ach.icon,
                ach.title,
                ach.description,
                ach.rarity.label(),
                format_amount(ach.reward)
            ));
        }
    }
    if reward > 0 {
        lines.push(SEP.to_string());
        lines.push(format!("💰 <b>Итого награда: +{} сыр.</b>", format_amount(reward)));
    }
    let _ = state.bot.send_html(chat_id, lines.join("\n")).await;
}

pub async fn cb_crash_cashout(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else { return };
    let data = cb.data.as_deref().unwrap_or("");
    let gid = data.strip_prefix("crash_cashout_").unwrap_or("");
    let Some((owner_id, ended, cur_mult)) = state
        .crash_store
        .active_games
        .get(gid)
        .map(|s| (s.user_id, s.cashed_out || s.finished, s.current_multiplier))
    else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Игра не найдена."), true)
            .await;
        return;
    };
    if cb.from.id != owner_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Это не ваш полет!"), true)
            .await;
        return;
    }
    if ended {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Уже завершено."), false)
            .await;
        return;
    }
    if cur_mult <= 1.0 {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⏳ Подождите взлета (>1.00x)..."), true)
            .await;
        return;
    }
    let _ = bot
        .answer_callback_query(&cb.id, Some("💰 Обналичено!"), false)
        .await;
    finish_cashout(state, gid, msg.message_id, false, false).await;
}

pub async fn cb_crash_auto_off(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let gid = data.strip_prefix("crash_auto_off_").unwrap_or("");
    let cleared = {
        if let Some(mut s) = state.crash_store.active_games.get_mut(gid) {
            if s.user_id == cb.from.id {
                s.auto_cashout = None;
                true
            } else {
                false
            }
        } else {
            false
        }
    };
    if cleared {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Авто-cashout отключен."), false)
            .await;
    } else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    }
}

async fn render_stats_card(store: &CrashStore, user_id: i64, full_name: &str) -> String {
    let inner = store.inner.lock().await;
    let st = inner
        .stats
        .get(&user_id)
        .cloned()
        .unwrap_or_else(|| CrashPlayerStats::new(user_id));
    let wr = st.win_rate();
    let win_bar = progress_bar(wr, 100.0, 14);
    let profit = st.profit();
    let profit_color = if profit >= 0 { "🟢" } else { "🔴" };
    let streak_emoji = match st.current_streak_type.as_str() {
        "win" => "🔥",
        "loss" => "🥶",
        _ => "⚪",
    };
    let total_ach = ACHIEVEMENTS_LIST.len();
    let completion = if total_ach > 0 {
        (st.achievements.len() as f64 / total_ach as f64) * 100.0
    } else {
        0.0
    };
    let ach_bar = progress_bar(completion, 100.0, 14);
    format!(
        "📊 <b>Статистика КРАШ-АВИАТОРА</b>\n{SEP}\n\
         👤 {full_name}\n\
         🎮 Всего полетов: <b>{}</b>\n\
         ✅ Выигрышей: <b>{}</b> ({wr:.1}%)\n\
         <code>{win_bar}</code>\n\
         ❌ Поражений: <b>{}</b>\n{SEP}\n\
         💰 Общий оборот: <b>{}</b>\n\
         {profit_color} Чистая прибыль: <b>{}</b>\n\
         📈 Средняя ставка: <b>{}</b>\n\
         💎 Макс. ставка: <b>{}</b>\n{SEP}\n\
         🏆 Лучший коэф.: <b>{:.2}x</b>\n\
         💎 Лучший выигрыш: <b>+{}</b>\n\
         💀 Худший проигрыш: <b>-{}</b>\n{SEP}\n\
         {streak_emoji} Текущий стрик: <b>{}</b> ({})\n\
         🔥 Макс. winstreak: <b>{}</b>\n\
         🥶 Макс. losestreak: <b>{}</b>\n{SEP}\n\
         🏅 Достижений: <b>{}/{total_ach}</b> ({completion:.1}%)\n\
         <code>{ach_bar}</code>\n\
         🪙 Награды получено: <b>{}</b> сыр.\n\
         ⭐ Рейтинг достижений: <b>{}</b>",
        st.games_total,
        st.games_won,
        st.games_lost,
        format_amount(st.total_bet),
        format_amount(profit),
        format_amount(st.avg_bet() as i64),
        format_amount(st.biggest_bet),
        st.best_multiplier,
        format_amount(st.best_win),
        format_amount(st.worst_loss),
        st.current_streak,
        st.current_streak_type,
        st.streak_wins,
        st.streak_losses,
        st.achievements.len(),
        format_amount(st.reward_received),
        st.achievement_score()
    )
}

fn stats_keyboard() -> InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button("🏅 Достижения", "crash_ach_0")
        .button("📜 История", "crash_history")
        .button("❌ Закрыть", "crash_close")
        .adjust_rows(&[2, 1])
        .as_markup()
}

async fn render_history_card(store: &CrashStore) -> String {
    let (avg, _, items) = history_snapshot(store).await;
    if items.is_empty() {
        return "📜 История пуста.".to_string();
    }
    let chunks: Vec<String> = items
        .iter()
        .map(|&m| {
            if m >= 50.0 {
                format!("🟥{m:.2}x")
            } else if m >= 10.0 {
                format!("🟣{m:.2}x")
            } else if m >= 5.0 {
                format!("🟡{m:.2}x")
            } else if m >= 2.0 {
                format!("🟢{m:.2}x")
            } else {
                format!("🔴{m:.2}x")
            }
        })
        .collect();
    let mut sorted = items.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    let median = if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    };
    let max_recent = sorted.last().copied().unwrap_or(0.0);

    let mut lines = vec!["📜 <b>История последних полетов</b>".to_string(), SEP.to_string()];
    for row in chunks.chunks(5) {
        lines.push(format!("<code>{}</code>", row.join("  ")));
    }
    lines.push(SEP.to_string());
    lines.push(format!("Среднее: <b>{avg:.2}x</b>"));
    lines.push(format!("Медиана: <b>{median:.2}x</b>"));
    lines.push(format!("Максимум: <b>{max_recent:.2}x</b>"));
    lines.join("\n")
}

async fn render_achievements_page(
    store: &CrashStore,
    user_id: i64,
    full_name: &str,
    page: usize,
    category: Option<AchCategory>,
) -> (String, InlineKeyboardMarkup) {
    let st = {
        let inner = store.inner.lock().await;
        inner
            .stats
            .get(&user_id)
            .cloned()
            .unwrap_or_else(|| CrashPlayerStats::new(user_id))
    };
    let mut items: Vec<&AchievementDef> = ACHIEVEMENTS_LIST
        .iter()
        .filter(|a| category.is_none_or(|c| a.category == c))
        .collect();
    items.sort_by(|a, b| {
        let ua = st.achievements.iter().any(|c| c == a.code);
        let ub = st.achievements.iter().any(|c| c == b.code);
        let da = st.achievement_dates.get(a.code).copied().unwrap_or(0.0);
        let db = st.achievement_dates.get(b.code).copied().unwrap_or(0.0);
        (if ua { 0 } else { 1 })
            .cmp(&(if ub { 0 } else { 1 }))
            .then_with(|| db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| a.rarity.weight().cmp(&b.rarity.weight()))
            .then_with(|| a.code.cmp(b.code))
    });

    let total = items.len();
    let total_pages = total.div_ceil(ACH_PAGE_SIZE).max(1);
    let page = page.min(total_pages - 1);
    let start = page * ACH_PAGE_SIZE;
    let slice = &items[start..(start + ACH_PAGE_SIZE).min(total)];

    let total_ach = ACHIEVEMENTS_LIST.len();
    let completion = if total_ach > 0 {
        (st.achievements.len() as f64 / total_ach as f64) * 100.0
    } else {
        0.0
    };
    let header_cat = match category {
        Some(c) => format!(" · {}", c.label()),
        None => String::new(),
    };
    let mut lines = vec![
        format!("🏅 <b>Достижения{header_cat} · {full_name}</b>"),
        SEP.to_string(),
        format!(
            "Прогресс: <b>{}/{total_ach}</b> ({completion:.1}%)",
            st.achievements.len()
        ),
        format!("<code>{}</code>", progress_bar(completion, 100.0, 14)),
        format!("⭐ Рейтинг: <b>{}</b>", st.achievement_score()),
        SEP.to_string(),
    ];

    if slice.is_empty() {
        lines.push("<i>В этой категории нет достижений.</i>".to_string());
    } else {
        for ach in slice {
            let unlocked = st.achievements.iter().any(|c| c == ach.code);
            let rm = ach.rarity.color();
            let rl = ach.rarity.label();
            if unlocked {
                let date_txt = st
                    .achievement_dates
                    .get(ach.code)
                    .map(|&d| format!(" · <i>{}</i>", format_date_dmy(d)))
                    .unwrap_or_default();
                lines.push(format!(
                    "✅ {} <b>{}</b> {rm}\n   <i>{}</i>\n   <b>+{}</b> · {rl}{date_txt}",
                    ach.icon,
                    ach.title,
                    ach.description,
                    format_amount(ach.reward)
                ));
            } else if ach.hidden {
                lines.push(format!(
                    "🔒 ❓ <b>???</b> {rm}\n   <i>Тайное достижение</i>\n   <b>+{}</b> · {rl}",
                    format_amount(ach.reward)
                ));
            } else {
                let prog = (ach.progress)(&st).clamp(0.0, 1.0);
                let bar = progress_bar(prog * 100.0, 100.0, 10);
                lines.push(format!(
                    "🔒 {} <b>{}</b> {rm}\n   <i>{}</i>\n   <b>+{}</b> · {rl}\n   <code>{bar}</code> {:.0}%",
                    ach.icon,
                    ach.title,
                    ach.description,
                    format_amount(ach.reward),
                    prog * 100.0
                ));
            }
            lines.push(String::new());
        }
    }
    lines.push(SEP.to_string());
    lines.push(format!("Страница {}/{total_pages}", page + 1));

    let mut b = InlineKeyboardBuilder::new().button(
        if category.is_none() { "• Все •" } else { "Все" },
        "crash_ach_cat_all",
    );
    for c in AchCategory::ALL {
        let lbl = if category == Some(c) {
            format!("• {}{} •", c.icon(), c.label())
        } else {
            format!("{}{}", c.icon(), c.label())
        };
        b = b.button(lbl, format!("crash_ach_cat_{}", c.as_str()));
    }
    let mut markup = b.adjust(3).as_markup();

    let mut nav = Vec::new();
    let cat_suffix = category
        .map(|c| format!("_{}", c.as_str()))
        .unwrap_or_default();
    if page > 0 {
        nav.push(InlineKeyboardButton {
            text: "⬅️".into(),
            callback_data: Some(format!("crash_ach_{}{cat_suffix}", page - 1)),
            url: None,
            web_app: None,
        });
    }
    nav.push(InlineKeyboardButton {
        text: format!("{}/{}", page + 1, total_pages),
        callback_data: Some("crash_noop".into()),
        url: None,
        web_app: None,
    });
    if page + 1 < total_pages {
        nav.push(InlineKeyboardButton {
            text: "➡️".into(),
            callback_data: Some(format!("crash_ach_{}{cat_suffix}", page + 1)),
            url: None,
            web_app: None,
        });
    }
    if !nav.is_empty() {
        markup.inline_keyboard.push(nav);
    }
    markup.inline_keyboard.push(vec![
        InlineKeyboardButton {
            text: "📊 Статистика".into(),
            callback_data: Some("crash_my_stats".into()),
            url: None,
            web_app: None,
        },
        InlineKeyboardButton {
            text: "🏆 Лидеры".into(),
            callback_data: Some("crash_ach_top".into()),
            url: None,
            web_app: None,
        },
    ]);
    markup.inline_keyboard.push(vec![InlineKeyboardButton {
        text: "❌ Закрыть".into(),
        callback_data: Some("crash_close".into()),
        url: None,
        web_app: None,
    }]);

    (lines.join("\n"), markup)
}

async fn render_ach_leaderboard(store: &CrashStore) -> String {
    let mut players: Vec<CrashPlayerStats> = {
        let inner = store.inner.lock().await;
        inner.stats.values().cloned().collect()
    };
    if players.is_empty() {
        return "🏆 Лидерборд пуст.".to_string();
    }
    players.sort_by(|a, b| {
        b.achievement_score()
            .cmp(&a.achievement_score())
            .then_with(|| b.achievements.len().cmp(&a.achievements.len()))
    });
    let medals = ["🥇", "🥈", "🥉"];
    let mut lines = vec!["🏆 <b>Топ-10 по достижениям</b>".to_string(), SEP.to_string()];
    for (i, st) in players.into_iter().take(10).enumerate() {
        let medal = medals
            .get(i)
            .map(|&m| m.to_string())
            .unwrap_or_else(|| format!("#{}", i + 1));
        lines.push(format!(
            "{medal} ID <code>{}</code> · ⭐ {} · 🏅 {}/{}",
            st.user_id,
            st.achievement_score(),
            st.achievements.len(),
            ACHIEVEMENTS_LIST.len()
        ));
    }
    lines.join("\n")
}

pub async fn cmd_crash_stats(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let full_name = escape_html(&user.full_name());
    let text = render_stats_card(&state.crash_store, user.id, &full_name).await;
    let _ = bot
        .send_message(SendMessageParams::new(message.chat.id, text).markup(Some(stats_keyboard())))
        .await;
}

pub async fn cmd_crash_history(state: &AppState, bot: &BotClient, message: &Message) {
    let text = render_history_card(&state.crash_store).await;
    let _ = bot.send_html(message.chat.id, text).await;
}

pub async fn cmd_crash_achievements(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let full_name = escape_html(&user.full_name());
    let (text, kb) = render_achievements_page(&state.crash_store, user.id, &full_name, 0, None).await;
    let _ = bot
        .send_message(SendMessageParams::new(message.chat.id, text).markup(Some(kb)))
        .await;
}

pub async fn cmd_crash_ach_top(state: &AppState, bot: &BotClient, message: &Message) {
    let text = render_ach_leaderboard(&state.crash_store).await;
    let kb = InlineKeyboardBuilder::new()
        .button("❌ Закрыть", "crash_close")
        .as_markup();
    let _ = bot
        .send_message(SendMessageParams::new(message.chat.id, text).markup(Some(kb)))
        .await;
}

pub async fn cmd_crash_top(state: &AppState, bot: &BotClient, message: &Message) {
    let mut players: Vec<CrashPlayerStats> = {
        let inner = state.crash_store.inner.lock().await;
        inner.stats.values().cloned().collect()
    };
    if players.is_empty() {
        let _ = bot.send_html(message.chat.id, "Топ пуст.").await;
        return;
    }
    players.sort_by_key(|p| std::cmp::Reverse(p.profit()));
    let medals = ["🥇", "🥈", "🥉"];
    let mut lines = vec![
        "🏆 <b>Топ-10 пилотов · по чистой прибыли</b>".to_string(),
        SEP.to_string(),
    ];
    for (i, st) in players.into_iter().take(10).enumerate() {
        let medal = medals
            .get(i)
            .map(|&m| m.to_string())
            .unwrap_or_else(|| format!("#{}", i + 1));
        lines.push(format!(
            "{medal} ID <code>{}</code> · 💰 {} · 🎯 {:.1}%",
            st.user_id,
            format_amount(st.profit()),
            st.win_rate()
        ));
    }
    let _ = bot.send_html(message.chat.id, lines.join("\n")).await;
}

pub async fn cmd_crash_themes(bot: &BotClient, message: &Message) {
    let mut b = InlineKeyboardBuilder::new();
    for theme in CrashTheme::ALL {
        b = b.button(
            format!("🎨 {}", theme.title()),
            format!("crash_theme_pref_{}", theme.as_str()),
        );
    }
    let _ = bot
        .send_message(
            SendMessageParams::new(
                message.chat.id,
                "🎨 <b>Выбери предпочитаемую тему оформления</b>:",
            )
            .markup(Some(b.adjust(2).as_markup())),
        )
        .await;
}

pub async fn cb_crash_info(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else { return };
    let data = cb.data.as_deref().unwrap_or("");
    let full_name = escape_html(&cb.from.full_name());

    if data == "crash_my_stats" {
        let text = render_stats_card(&state.crash_store, cb.from.id, &full_name).await;
        let _ = bot
            .send_message(
                SendMessageParams::new(msg.chat.id, text).markup(Some(stats_keyboard())),
            )
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    } else if data == "crash_history" {
        let text = render_history_card(&state.crash_store).await;
        let _ = bot.send_html(msg.chat.id, text).await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    } else if data == "crash_ach_top" {
        let text = render_ach_leaderboard(&state.crash_store).await;
        let kb = InlineKeyboardBuilder::new()
            .button("❌ Закрыть", "crash_close")
            .as_markup();
        let _ = bot
            .send_message(SendMessageParams::new(msg.chat.id, text).markup(Some(kb)))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    } else if let Some(raw_cat) = data.strip_prefix("crash_ach_cat_") {
        let cat = if raw_cat == "all" {
            None
        } else {
            AchCategory::from_str_opt(raw_cat)
        };
        let (text, kb) =
            render_achievements_page(&state.crash_store, cb.from.id, &full_name, 0, cat).await;
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(msg.chat.id, msg.message_id, text).markup(Some(kb)),
            )
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    } else if let Some(rest) = data.strip_prefix("crash_ach_") {
        let mut parts = rest.splitn(2, '_');
        let page = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        let cat = parts.next().and_then(AchCategory::from_str_opt);
        let (text, kb) =
            render_achievements_page(&state.crash_store, cb.from.id, &full_name, page, cat).await;
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(msg.chat.id, msg.message_id, text).markup(Some(kb)),
            )
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    } else {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_math_and_achievements() {
        assert_eq!(ACHIEVEMENTS_LIST.len(), 38);
        assert_eq!(multiplier_at_step(0), 1.0);
        assert!(multiplier_at_step(10) > 2.0);
        assert_eq!(format_amount(1_500_000), "1.50M");
        assert_eq!(format_amount(1_200), "1.2K");
        assert_eq!(progress_bar(50.0, 100.0, 10), "█████░░░░░");

        let mut st = CrashPlayerStats::new(1);
        st.games_total = 1;
        st.games_won = 1;
        st.total_bet = 1000;
        let mut log = Vec::new();
        let st_snap = st.clone();
        let ctx = AchievementContext {
            stats: &st_snap,
            bet: 1000,
            multiplier: 2.5,
            duration: 1.5,
            net_profit: 1500,
            is_win: true,
            crash_point: 2.55,
            auto_used: true,
            near_miss: true,
            session_peak: 2.55,
        };
        let (unlocked, reward) = evaluate_achievements_for_player(&mut st, &mut log, &ctx);
        assert!(unlocked.contains(&"first_flight"));
        assert!(unlocked.contains(&"first_win"));
        assert!(unlocked.contains(&"double_up"));
        assert!(unlocked.contains(&"speedrun"));
        assert!(unlocked.contains(&"automate"));
        assert!(unlocked.contains(&"near_miss"));
        assert!(reward > 0);
    }
}
