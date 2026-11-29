use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use bytes::Bytes;
use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageCaptionParams, EditMessageReplyMarkupParams,
    EditMessageTextParams, InlineKeyboardBuilder, InlineKeyboardMarkup, Message, SendMessageParams,
};
use rand::seq::SliceRandom;
use rand::Rng;
use serde_json::{json, Value};

use crate::chart_render::render_fallback_card_png;
use crate::escape::escape_html;
use crate::state::{AppState, CardDuel};

pub const TOTAL_CARDS: usize = 200;
pub const PAGE_SIZE: usize = 10;
pub const PITY_THRESHOLD: i64 = 20;
pub const MAX_CARD_LEVEL: i64 = 5;
pub const TELEGRAM_CAPTION_LIMIT: usize = 1024;

#[derive(Clone, Debug)]
pub struct RarityMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub emoji: &'static str,
    pub stars: usize,
    pub shards: i64,
    pub power: i64,
    pub accent: (u8, u8, u8),
    pub bg: (u8, u8, u8),
    pub banner: &'static str,
}

pub const RARITY_ORDER: [&str; 7] = [
    "COMMON",
    "UNCOMMON",
    "RARE",
    "EPIC",
    "LEGENDARY",
    "MYTHIC",
    "SECRET",
];

pub fn rarity_meta(id: &str) -> &'static RarityMeta {
    const LIST: &[RarityMeta] = &[
        RarityMeta {
            id: "COMMON",
            name: "Обычная",
            emoji: "⚪️",
            stars: 1,
            shards: 5,
            power: 10,
            accent: (185, 195, 210),
            bg: (24, 26, 36),
            banner: "⚪️ ОБЫЧНАЯ КАРТА",
        },
        RarityMeta {
            id: "UNCOMMON",
            name: "Необычная",
            emoji: "🟢",
            stars: 2,
            shards: 12,
            power: 25,
            accent: (72, 215, 120),
            bg: (18, 34, 26),
            banner: "🟢 НЕОБЫЧНЫЙ ДРОП",
        },
        RarityMeta {
            id: "RARE",
            name: "Редкая",
            emoji: "🔵",
            stars: 3,
            shards: 30,
            power: 55,
            accent: (65, 165, 255),
            bg: (16, 26, 44),
            banner: "🔵✨ РЕДКИЙ ДРОП!",
        },
        RarityMeta {
            id: "EPIC",
            name: "Эпическая",
            emoji: "🟣",
            stars: 4,
            shards: 75,
            power: 110,
            accent: (180, 90, 245),
            bg: (32, 18, 46),
            banner: "🟣🔮 ЭПИЧЕСКИЙ ДРОП!",
        },
        RarityMeta {
            id: "LEGENDARY",
            name: "Легендарная",
            emoji: "🟡",
            stars: 5,
            shards: 180,
            power: 230,
            accent: (255, 210, 55),
            bg: (44, 32, 14),
            banner: "🟡⚡️ ЛЕГЕНДАРНЫЙ ДРОП! ⚡️🟡",
        },
        RarityMeta {
            id: "MYTHIC",
            name: "Мифическая",
            emoji: "🔴",
            stars: 6,
            shards: 350,
            power: 420,
            accent: (245, 55, 85),
            bg: (46, 14, 22),
            banner: "🔴🔥 МИФИЧЕСКИЙ ДРОП! 🔥🔴",
        },
        RarityMeta {
            id: "SECRET",
            name: "Секретная",
            emoji: "🌈",
            stars: 7,
            shards: 700,
            power: 777,
            accent: (255, 120, 210),
            bg: (36, 16, 44),
            banner: "🌈💎 СЕКРЕТНАЯ АНОМАЛИЯ! 💎🌈",
        },
    ];
    LIST.iter().find(|r| r.id == id).unwrap_or(&LIST[0])
}

pub fn craft_cost(rarity: &str) -> Option<i64> {
    match rarity {
        "COMMON" => Some(20),
        "UNCOMMON" => Some(50),
        "RARE" => Some(120),
        "EPIC" => Some(300),
        "LEGENDARY" => Some(750),
        "MYTHIC" => Some(1500),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct CaseDef {
    pub id: &'static str,
    pub name: &'static str,
    pub price: i64,
    pub tagline: &'static str,
    pub chances: &'static [(&'static str, f64)],
}

pub const CASES: &[CaseDef] = &[
    CaseDef {
        id: "free_case",
        name: "🎁 Бесплатный Кейс (12ч)",
        price: 0,
        tagline: "Доступен каждые 12 часов. Шанс поймать редкую свинку бесплатно!",
        chances: &[
            ("COMMON", 56.0),
            ("UNCOMMON", 28.0),
            ("RARE", 11.5),
            ("EPIC", 3.5),
            ("LEGENDARY", 0.9),
            ("MYTHIC", 0.1),
        ],
    },
    CaseDef {
        id: "common_case",
        name: "📦 Простой Кейс",
        price: 10_000,
        tagline: "Базовый кейс для быстрого старта коллекции и фарма осколков.",
        chances: &[
            ("COMMON", 68.0),
            ("UNCOMMON", 23.0),
            ("RARE", 8.0),
            ("EPIC", 1.0),
        ],
    },
    CaseDef {
        id: "epic_case",
        name: "🔮 Эпический Кейс",
        price: 50_000,
        tagline: "Только от Редкой и выше — сбалансированный выбор коллекционера.",
        chances: &[
            ("RARE", 72.0),
            ("EPIC", 22.5),
            ("LEGENDARY", 4.8),
            ("MYTHIC", 0.65),
            ("SECRET", 0.05),
        ],
    },
    CaseDef {
        id: "royal_case",
        name: "👑 Королевский Кейс",
        price: 150_000,
        tagline: "Повышенный шанс на Эпических, Легендарных и Мифических свинок!",
        chances: &[
            ("RARE", 38.0),
            ("EPIC", 45.0),
            ("LEGENDARY", 14.0),
            ("MYTHIC", 2.75),
            ("SECRET", 0.25),
        ],
    },
    CaseDef {
        id: "secret_case",
        name: "🕳 Тайный Кейс",
        price: 350_000,
        tagline: "Элитный кейс без мусора. Минимум Эпик, лучший шанс на Секретку!",
        chances: &[
            ("EPIC", 60.0),
            ("LEGENDARY", 30.0),
            ("MYTHIC", 9.0),
            ("SECRET", 1.0),
        ],
    },
];

pub struct CardSetDef {
    pub id: &'static str,
    pub name: &'static str,
    pub cards: &'static [&'static str],
    pub reward_shards: i64,
}

pub const CARD_SETS: &[CardSetDef] = &[
    CardSetDef {
        id: "bathhouse",
        name: "🧖‍♂️ Банная Братва",
        cards: &["meme_4", "meme_5", "meme_12", "meme_20", "meme_40"],
        reward_shards: 120,
    },
    CardSetDef {
        id: "cheese_empire",
        name: "🧀 Сырная Империя",
        cards: &["meme_1", "meme_2", "meme_3", "meme_24", "meme_80"],
        reward_shards: 250,
    },
    CardSetDef {
        id: "cyber_pigs",
        name: "🤖 Кибер-Хрюши",
        cards: &["meme_16", "meme_32", "meme_60", "meme_100", "meme_160"],
        reward_shards: 350,
    },
    CardSetDef {
        id: "night_watch",
        name: "🌙 Ночной Дозор",
        cards: &["meme_8", "meme_28", "meme_48", "meme_120", "meme_180"],
        reward_shards: 280,
    },
    CardSetDef {
        id: "secret_order",
        name: "🌈 Тайный Орден",
        cards: &["meme_77", "meme_140", "meme_199", "meme_200"],
        reward_shards: 600,
    },
];

#[derive(Clone, Debug)]
pub struct PigCard {
    pub id: String,
    pub name: String,
    pub rarity: &'static str,
    pub description: String,
    pub bonus_multiplier: f64,
    pub bonus_flat: i64,
    pub power: i64,
}

pub struct CardCatalog {
    pub by_id: HashMap<String, PigCard>,
    pub sorted_keys: Vec<String>,
    pub by_rarity: HashMap<&'static str, Vec<String>>,
}

const PIG_TITLES: &[&str] = &[
    "Свинка Пухляш", "Капитан Морсвак", "Свинка в Маске", "Глава Свинячьей Мафии",
    "Свинка-Бизнесмен", "Берёзовый Пацан", "Баняпузик", "Свинка-Шпион", "Император Свинок",
    "Свинка-Геймер", "Гангстер Пушок", "Пушистый Банщик", "Свинка-Авиатор", "Пророк Свинок",
    "Свинка-Загадка", "Золотая Свинка", "Космический Хрюш", "Мастер Веника", "Свинка-Джазмен",
    "Свинка-Повар", "Свинка-Программист", "Капибара-Брат", "Свинка-Детектив", "Свинка-Самурай",
    "Свинка-Трейдер", "Сырный Барон", "Свинка-Алхимик", "Повелитель Огурцов", "Хрюндель Нео",
    "Свинка-Бард", "Страж Холодильника", "Свинка-Хакер", "Агент Хрю-007", "Свинка-Фараон",
];

const PIG_TRAITS: &[&str] = &[
    "с золотым моноклем", "в банном халате", "с неоновыми ушами", "в очках из будущего",
    "с запасом огурцов", "из параллельной бани", "с секретным чемоданом", "в короне из сыра",
    "на турбо-самокате", "с катаной из бамбука", "в худи оверсайз", "с платиновым веником",
];

const PIG_DESCS: &[&str] = &[
    "Любит свежий огурчик и абсолютную тишину перед банным паром.",
    "Контролирует все теневые поставки берёзовых веников в районе.",
    "Древняя морская свинка, знающая короткий путь к сыроежкам.",
    "Хитрый хрюшка, взломавший систему выпадения редких кейсов.",
    "Каждый день приносит стабильный пассивный доход своему владельцу.",
    "Охраняет подступы к парилке и не пускает спамеров в чат.",
    "Обладает пушистой шёрсткой и невероятно харизматичным взглядом!",
    "Легенда гласит, что если погладить её по ушку — следующий кейс окупится.",
    "Работает на чистом кофеине, сыре и хорошем настроении.",
];

static CATALOG: OnceLock<CardCatalog> = OnceLock::new();

pub fn catalog() -> &'static CardCatalog {
    CATALOG.get_or_init(|| {
        let mut by_id = HashMap::with_capacity(TOTAL_CARDS);
        let mut sorted_keys = Vec::with_capacity(TOTAL_CARDS);
        let mut by_rarity: HashMap<&'static str, Vec<String>> = HashMap::new();

        for i in 1..=TOTAL_CARDS {
            let cid = format!("meme_{i}");
            let card = match cid.as_str() {
                "meme_1" => PigCard {
                    id: cid.clone(),
                    name: "Золотой Дракон".into(),
                    rarity: "LEGENDARY",
                    description: "Могущественное существо древности. Приносит горы золота и сыра.".into(),
                    bonus_multiplier: 0.015,
                    bonus_flat: 300,
                    power: rarity_meta("LEGENDARY").power + (300.0 * 0.25) as i64,
                },
                "meme_2" => PigCard {
                    id: cid.clone(),
                    name: "Тёмный Рыцарь".into(),
                    rarity: "EPIC",
                    description: "Защитник слабых, блуждающий в тени ночи.".into(),
                    bonus_multiplier: 0.006,
                    bonus_flat: 120,
                    power: rarity_meta("EPIC").power + (120.0 * 0.25) as i64,
                },
                "meme_3" => PigCard {
                    id: cid.clone(),
                    name: "Император".into(),
                    rarity: "LEGENDARY",
                    description: "Правитель великой сырной империи.".into(),
                    bonus_multiplier: 0.018,
                    bonus_flat: 450,
                    power: rarity_meta("LEGENDARY").power + (450.0 * 0.25) as i64,
                },
                "meme_4" => PigCard {
                    id: cid.clone(),
                    name: "Меченосец".into(),
                    rarity: "COMMON",
                    description: "Обычный стражник на посту у входа в парилку.".into(),
                    bonus_multiplier: 0.0003,
                    bonus_flat: 3,
                    power: rarity_meta("COMMON").power + (3.0 * 0.25) as i64,
                },
                "meme_5" => PigCard {
                    id: cid.clone(),
                    name: "Лесной Маг".into(),
                    rarity: "UNCOMMON",
                    description: "Мастер природной магии, отваров и берёзовых веников.".into(),
                    bonus_multiplier: 0.0009,
                    bonus_flat: 15,
                    power: rarity_meta("UNCOMMON").power + (15.0 * 0.25) as i64,
                },
                "meme_77" => PigCard {
                    id: cid.clone(),
                    name: "Хрюшка-Аномалия 77".into(),
                    rarity: "SECRET",
                    description: "Сбой в матрице сырной экономики. Вибрирует на частоте чистого профита.".into(),
                    bonus_multiplier: 0.040,
                    bonus_flat: 1200,
                    power: rarity_meta("SECRET").power + (1200.0 * 0.25) as i64,
                },
                "meme_199" => PigCard {
                    id: cid.clone(),
                    name: "Древний Пармастер".into(),
                    rarity: "MYTHIC",
                    description: "Повелитель стоградусного пара. Одного взмаха веника хватает на джекпот.".into(),
                    bonus_multiplier: 0.028,
                    bonus_flat: 750,
                    power: rarity_meta("MYTHIC").power + (750.0 * 0.25) as i64,
                },
                "meme_200" => PigCard {
                    id: cid.clone(),
                    name: "Абсолютный Свин-Творец".into(),
                    rarity: "SECRET",
                    description: "Мифическая финальная карта коллекции. Сияет всеми цветами сыра.".into(),
                    bonus_multiplier: 0.050,
                    bonus_flat: 1500,
                    power: rarity_meta("SECRET").power + (1500.0 * 0.25) as i64,
                },
                _ => {
                    let (rarity, mult, flat, prefix) = if i % 100 == 0 {
                        ("SECRET", 0.045, 1200, "🌈 Секретная")
                    } else if i % 50 == 0 {
                        ("MYTHIC", 0.025, 650, "🔴 Мифическая")
                    } else if i % 40 == 0 {
                        ("LEGENDARY", 0.015, 300, "🌟 Легендарная")
                    } else if i % 20 == 0 {
                        ("EPIC", 0.006, 120, "🔮 Эпическая")
                    } else if i % 8 == 0 {
                        ("RARE", 0.0024, 45, "🔵 Редкая")
                    } else if i % 4 == 0 {
                        ("UNCOMMON", 0.0009, 15, "🟢 Необычная")
                    } else {
                        ("COMMON", 0.0003, 3, "⚪️ Обычная")
                    };
                    let title = PIG_TITLES[(i - 1) % PIG_TITLES.len()];
                    let trait_s = PIG_TRAITS[((i - 1) / PIG_TITLES.len()) % PIG_TRAITS.len()];
                    let desc = PIG_DESCS[(i * 3) % PIG_DESCS.len()];
                    PigCard {
                        id: cid.clone(),
                        name: format!("{prefix}: {title} {trait_s}"),
                        rarity,
                        description: format!("{desc} (№{i})"),
                        bonus_multiplier: mult,
                        bonus_flat: flat,
                        power: rarity_meta(rarity).power + (i as i64 % 15),
                    }
                }
            };
            by_rarity.entry(card.rarity).or_default().push(cid.clone());
            by_id.insert(cid.clone(), card);
            sorted_keys.push(cid);
        }
        CardCatalog {
            by_id,
            sorted_keys,
            by_rarity,
        }
    })
}

#[derive(Clone, Copy, Debug)]
pub struct MemeBonuses {
    pub multiplier: f64,
    pub flat: i64,
}

pub fn get_user_meme_bonuses(user_data: &Value) -> MemeBonuses {
    let cat = catalog();
    let Some(mc) = user_data.get("meme_cards").and_then(|v| v.as_object()) else {
        return MemeBonuses {
            multiplier: 0.0,
            flat: 0,
        };
    };
    let mut mult = 0.0_f64;
    let mut flat = 0_i64;
    for (cid, cnt_val) in mc {
        let cnt = cnt_val.as_i64().unwrap_or(0);
        if cnt > 0 {
            if let Some(card) = cat.by_id.get(cid) {
                mult += card.bonus_multiplier * (cnt as f64);
                flat += card.bonus_flat * cnt;
            }
        }
    }
    MemeBonuses {
        multiplier: mult,
        flat,
    }
}

pub fn fmt_num(value: i64) -> String {
    crate::utils::format_spaces(value)
}

fn fmt_seconds(sec: f64) -> String {
    let s = sec.round().max(1.0) as i64;
    if s >= 60 {
        let m = s / 60;
        let rem = s % 60;
        if rem > 0 {
            format!("{m}м {rem}с")
        } else {
            format!("{m}м")
        }
    } else {
        format!("{s} сек.")
    }
}

fn make_progress_bar(current: i64, total: i64, length: usize) -> String {
    if total <= 0 {
        return "▱".repeat(length);
    }
    let ratio = (current as f64 / total as f64).clamp(0.0, 1.0);
    let filled = (ratio * length as f64).round() as usize;
    let filled = filled.min(length);
    format!("{}{}", "▰".repeat(filled), "▱".repeat(length - filled))
}

fn trim_caption(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= TELEGRAM_CAPTION_LIMIT {
        text.to_string()
    } else {
        let mut s: String = chars[..TELEGRAM_CAPTION_LIMIT - 3].iter().collect();
        s.push_str("...");
        s
    }
}

fn player_mention(user: &kazik_tg::User) -> String {
    let name = escape_html(&user.full_name());
    let disp = if name.is_empty() { "Игрок" } else { &name };
    format!("<a href=\"tg://user?id={}\">{disp}</a>", user.id)
}

fn get_rarity_stars(rarity: &str) -> String {
    let s = rarity_meta(rarity).stars;
    format!("{}{}", "★".repeat(s), "☆".repeat(7_usize.saturating_sub(s)))
}

fn get_card_level(data: &Value, card_id: &str) -> i64 {
    data.get("card_levels")
        .and_then(|v| v.get(card_id))
        .and_then(|v| v.as_i64())
        .unwrap_or(1)
        .clamp(1, MAX_CARD_LEVEL)
}

fn get_effective_power(card: &PigCard, level: i64) -> i64 {
    let mult = 1.0 + 0.15 * ((level - 1).max(0) as f64);
    ((card.power as f64) * mult).round() as i64
}

fn get_temper_cost(rarity: &str, current_level: i64) -> i64 {
    rarity_meta(rarity).shards * current_level
}

fn format_card_bonuses(card: &PigCard, level: i64) -> String {
    let mut lines = Vec::new();
    let mult_pct = (card.bonus_multiplier * 100.0 * 100.0).round() / 100.0;
    if mult_pct > 0.0 {
        lines.push(format!("✨ Множитель • <b>+{mult_pct}%</b> к /bonus"));
    }
    if card.bonus_flat > 0 {
        lines.push(format!("💰 Доход • <b>+{}</b> сыр./день", fmt_num(card.bonus_flat)));
    }
    let eff_power = get_effective_power(card, level);
    let lvl_tag = if level > 1 {
        format!(" <i>(Ур. {level}/{MAX_CARD_LEVEL})</i>")
    } else {
        String::new()
    };
    lines.push(format!("⚔️ Сила • <b>{eff_power} ⚡</b>{lvl_tag}"));
    lines.join("\n")
}

fn check_cd(state: &AppState, chat_id: i64, user_id: i64, action: &'static str) -> Result<(), f64> {
    if user_id == state.config.creator_id || state.config.creator_ids.contains(&user_id) {
        return Ok(());
    }
    let now = now_secs();
    if let Some(exp) = state.card_cooldowns.get(&(chat_id, user_id, action)) {
        if now < *exp {
            return Err((*exp - now).max(0.1));
        }
    }
    Ok(())
}

fn trigger_cd(state: &AppState, chat_id: i64, user_id: i64, action: &'static str) {
    if user_id == state.config.creator_id || state.config.creator_ids.contains(&user_id) {
        return;
    }
    let secs = match action {
        "card_info" => 15.0,
        "case_open" => 10.0,
        "free_case_spam" => 30.0,
        "collection_cmd" => 10.0,
        "shop_cmd" => 10.0,
        "help_cmd" => 15.0,
        "craft" => 5.0,
        "duel" => 60.0,
        _ => 1.2,
    };
    state
        .card_cooldowns
        .insert((chat_id, user_id, action), now_secs() + secs);
}

fn anim_delay() -> Duration {
    if std::env::var("KAZIK_FAST_ANIM").as_deref() == Ok("1") {
        Duration::from_millis(5)
    } else {
        Duration::from_millis(500)
    }
}

fn roll_card_from_case(
    state: &AppState,
    case: &CaseDef,
    user_id: i64,
    pity_count: i64,
) -> Option<(String, bool)> {
    let cat = catalog();
    let mut rng = rand::thread_rng();

    if user_id == state.config.creator_id || state.config.creator_ids.contains(&user_id) {
        let pool: Vec<&str> = ["SECRET", "MYTHIC", "LEGENDARY", "EPIC"]
            .into_iter()
            .filter(|r| cat.by_rarity.get(r).is_some_and(|v| !v.is_empty()))
            .collect();
        let r = *pool.choose(&mut rng)?;
        let cid = cat.by_rarity.get(r)?.choose(&mut rng)?.clone();
        return Some((cid, false));
    }

    if pity_count + 1 >= PITY_THRESHOLD && case.id != "common_case" {
        let pity_pool = [("LEGENDARY", 82.0), ("MYTHIC", 16.0), ("SECRET", 2.0)];
        let r = weighted_pick(&mut rng, &pity_pool);
        if let Some(list) = cat.by_rarity.get(r) {
            if let Some(cid) = list.choose(&mut rng) {
                return Some((cid.clone(), true));
            }
        }
    }

    let r = weighted_pick(&mut rng, case.chances);
    let list = cat.by_rarity.get(r)?;
    let cid = list.choose(&mut rng)?.clone();
    Some((cid, false))
}

fn weighted_pick<'a>(rng: &mut impl Rng, items: &[(&'a str, f64)]) -> &'a str {
    let total: f64 = items.iter().map(|(_, w)| *w).sum();
    if total <= 0.0 {
        return items[0].0;
    }
    let mut roll = rng.gen::<f64>() * total;
    for &(key, w) in items {
        if roll < w {
            return key;
        }
        roll -= w;
    }
    items.last().unwrap().0
}

fn load_card_photo_bytes(state: &AppState, card_id: &str) -> (String, Vec<u8>) {
    let base = Path::new(&state.config.assets_root).join("cards");
    for ext in ["jpg", "png", "webp"] {
        let p = base.join(format!("{card_id}.{ext}"));
        if let Ok(b) = std::fs::read(&p) {
            return (format!("{card_id}.{ext}"), b);
        }
    }
    let num: usize = card_id
        .split('_')
        .next_back()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let pig_key = format!("pig_{:03}", ((num - 1) % 200) + 1);
    for dir in [base.join("guinea_pigs"), base.clone()] {
        for ext in ["jpg", "png", "webp"] {
            let p = dir.join(format!("{pig_key}.{ext}"));
            if let Ok(b) = std::fs::read(&p) {
                return (format!("{pig_key}.{ext}"), b);
            }
        }
    }

    let card = &catalog().by_id[card_id];
    let r = rarity_meta(card.rarity);
    let png = render_fallback_card_png(
        &num.to_string(),
        &card.name,
        r.name,
        r.accent,
        r.bg,
    )
    .unwrap_or_default();
    (format!("{card_id}.png"), png)
}

async fn send_card_message(
    state: &AppState,
    bot: &BotClient,
    chat_id: i64,
    card_id: &str,
    text: &str,
    markup: Option<&InlineKeyboardMarkup>,
) {
    let caption = trim_caption(text);
    let (filename, bytes) = load_card_photo_bytes(state, card_id);
    if !bytes.is_empty()
        && bot
            .send_photo(chat_id, &filename, Bytes::from(bytes), Some(&caption), markup)
            .await
            .is_ok()
    {
        return;
    }
    let _ = bot
        .send_message(SendMessageParams::new(chat_id, caption).markup(markup.cloned()))
        .await;
}

fn build_card_caption_markup(
    card_key: &str,
    user_id: i64,
    is_fav: bool,
    can_temper: bool,
    temper_cost: i64,
) -> InlineKeyboardMarkup {
    let fav_text = if is_fav { "⭐️ На витрине" } else { "☆ На витрину" };
    let mut b = InlineKeyboardBuilder::new()
        .button(fav_text, format!("card_fav_{card_key}_{user_id}"));
    if can_temper {
        b = b.button(
            format!("⬆️ Закалить ({temper_cost} 🧀)"),
            format!("card_temper_{card_key}_{user_id}"),
        );
    }
    b = b
        .button("🎒 Коллекция", format!("card_page_0_all_{user_id}"))
        .button("❌ Закрыть", format!("card_close_{user_id}"));
    if can_temper {
        b.adjust_rows(&[2, 2]).as_markup()
    } else {
        b.adjust_rows(&[2, 1]).as_markup()
    }
}

fn build_animation_slides(mention: &str, rarity: &str) -> Vec<String> {
    let mut slides = vec![
        format!("🎰 <b>Открытие кейса</b> • {mention}\n\n[▱▱▱▱▱▱▱▱▱▱] 0%\n⚪️🟢🔵 <i>Раскручиваем барабан...</i>"),
        format!("🎰 <b>Открытие кейса</b> • {mention}\n\n[▰▰▰▱▱▱▱▱▱▱] 30%\n🌀 <i>Тасуем колоду свинок...</i>"),
        format!("🎰 <b>Открытие кейса</b> • {mention}\n\n[▰▰▰▰▰▰▱▱▱▱] 60%\n✨ <i>Сверяем редкость и ауру...</i>"),
    ];
    if matches!(rarity, "LEGENDARY" | "MYTHIC" | "SECRET") {
        slides.push(format!("🎰 <b>Открытие кейса</b> • {mention}\n\n[▰▰▰▰▰▰▰▰▰▱] 90%\n⚡️ <i>СИГНАЛ ВЫСОКОЙ РЕДКОСТИ...</i>"));
        slides.push(format!("🎰 <b>Открытие кейса</b> • {mention}\n\n[▰▰▰▰▰▰▰▰▰▰] 100%\n🔥💥 <b>УЛЬТРА-ВСПЫШКА! ЧТО-ТО МОЩНОЕ!</b> 💥🔥"));
    } else if matches!(rarity, "RARE" | "EPIC") {
        slides.push(format!("🎰 <b>Открытие кейса</b> • {mention}\n\n[▰▰▰▰▰▰▰▰▰▰] 100%\n✨ <b>ЯРКАЯ ВСПЫШКА! ГОТОВО!</b>"));
    } else {
        slides.push(format!("🎰 <b>Открытие кейса</b> • {mention}\n\n[▰▰▰▰▰▰▰▰▰▰] 100%\n🎉 <b>ГОТОВО!</b>"));
    }
    slides
}

fn build_drop_caption(
    title: &str,
    mention: &str,
    card_id: &str,
    was_owned: bool,
    gained_shards: i64,
    new_pity: i64,
    triggered_pity: bool,
    level: i64,
) -> String {
    let card = &catalog().by_id[card_id];
    let r = rarity_meta(card.rarity);
    let num = card_id.strip_prefix("meme_").unwrap_or(card_id);
    let stars = get_rarity_stars(card.rarity);
    let pity_bar = make_progress_bar(new_pity, PITY_THRESHOLD, 8);

    let mut badges = Vec::new();
    if !was_owned {
        badges.push("🆕 <b>НОВАЯ КАРТА В КОЛЛЕКЦИИ!</b>".to_string());
    } else {
        badges.push(format!("♻️ Дубликат → <b>+{gained_shards} 🧀 осколков</b>"));
    }
    if triggered_pity {
        badges.push("🎯 <b>СРАБОТАЛ ГАРАНТ!</b>".to_string());
    }
    format!(
        "{title}\n{}\n👤 Выбил(а) • {mention}\n┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n{}\n\n\
         🃏 «<b>{}</b>» (№{num})\n💎 Редкость • {} <b>{}</b> <code>[{stars}]</code>\n\
         {}\n┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n🎯 Гарант: [{pity_bar}] <b>{new_pity}/{PITY_THRESHOLD}</b>",
        r.banner,
        badges.join("\n"),
        card.name,
        r.emoji,
        r.name,
        format_card_bonuses(card, level),
    )
}

fn build_guide_text(mention: Option<&str>) -> String {
    let owner_line = mention
        .map(|m| format!("👤 Для игрока • {m}\n"))
        .unwrap_or_default();
    format!(
        "📖 <b>ГАЙД ПО СИСТЕМЕ КАРТОЧЕК</b> 📖\n\
         ┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n\
         {owner_line}\n\
         <b>1️⃣ Как получать карточки?</b>\n\
         • <code>/бк</code> — бесплатный кейс каждые 12 часов.\n\
         • <code>/cases</code> — магазин кейсов за сыроежки (чем дороже кейс, тем выше шанс на редких свинок).\n\
         • 🎯 <b>Гарант:</b> каждые <b>{PITY_THRESHOLD} открытий</b> без 🟡 Легендарной+ карты срабатывает 100% гарант!\n\n\
         <b>2️⃣ Зачем нужны дубликаты и 🧀 Осколки?</b>\n\
         • Повторная карта из кейса автоматически даёт <b>Сырные Осколки</b>.\n\
         • В <code>/forge</code> (Кузница) за осколки можно скрафтить <b>гарантированно НОВУЮ</b> карту!\n\
         • В <code>/card_info [№]</code> можно <b>⬆️ Закалить</b> карту (дубликат + осколки), подняв её уровень (до {MAX_CARD_LEVEL}) и силу для дуэлей.\n\n\
         <b>3️⃣ Сеты, Витрина и Дуэли</b>\n\
         • <code>/sets</code> — собирайте тематические альбомы и забирайте награды в 🧀 осколках.\n\
         • <code>/cards</code> — коллекция с фильтрами. В <code>/card_info</code> поставьте лучшую карту на <b>⭐️ Витрину</b>.\n\
         • <code>/card_duel</code> (ответом на сообщение) — битва картами с Витрины за <b>+15 🧀</b>!\n\n\
         <b>4️⃣ Анти-спам</b>\n\
         • На команды и открытие кейсов действуют короткие КД, чтобы не флудить в чате."
    )
}

fn build_shop_text(data: &Value, mention: &str) -> String {
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let shards = data.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0);
    let pity = data.get("card_pity").and_then(|v| v.as_i64()).unwrap_or(0);
    let pity_bar = make_progress_bar(pity, PITY_THRESHOLD, 10);

    let cases_block: Vec<String> = CASES
        .iter()
        .map(|c| {
            let price_str = if c.price == 0 {
                "БЕСПЛАТНО".to_string()
            } else {
                format!("{} сыр.", fmt_num(c.price))
            };
            let chance_parts: Vec<String> = c
                .chances
                .iter()
                .map(|&(r, ch)| {
                    let m = rarity_meta(r);
                    format!("{} {} {ch}%", m.emoji, m.name)
                })
                .collect();
            format!(
                "▸ {} — <b>{price_str}</b>\n<i>{}\nШансы: {}</i>",
                c.name,
                c.tagline,
                chance_parts.join(" | ")
            )
        })
        .collect();

    format!(
        "🎴 <b>МАГАЗИН КЕЙСОВ С КАРТОЧКАМИ</b> 🎴\n\
         ┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n\
         👤 Игрок • {mention}\n\
         💰 Баланс: <b>{}</b> сыр.  |  🧀 Осколки: <b>{}</b>\n\
         🎯 Гарант Легендарки+: [{pity_bar}] <b>{pity}/{PITY_THRESHOLD}</b>\n\
         ┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n\n{}",
        fmt_num(balance),
        fmt_num(shards),
        cases_block.join("\n\n")
    )
}

fn build_shop_keyboard(user_id: i64) -> InlineKeyboardMarkup {
    let mut b = InlineKeyboardBuilder::new();
    for c in CASES {
        if c.id == "free_case" {
            b = b.button(format!("{} — Открыть", c.name), format!("open_free_case_cb_{user_id}"));
        } else {
            b = b.button(
                format!("{} — {} сыр.", c.name, fmt_num(c.price)),
                format!("card_buy_{}_{user_id}", c.id),
            );
        }
    }
    b.button("🎒 Коллекция", format!("card_page_0_all_{user_id}"))
        .button("🔨 Кузница", format!("card_forge_{user_id}"))
        .button("📖 Гайд", format!("card_guide_{user_id}"))
        .button("❌ Закрыть", format!("card_close_{user_id}"))
        .adjust_rows(&[1, 1, 1, 1, 1, 2, 2])
        .as_markup()
}

pub fn is_free_case_trigger(text: &str) -> bool {
    let low = text.trim().to_lowercase();
    matches!(
        low.as_str(),
        "free_case" | "freecase" | "bonus_case" | "bonuscase" | "daily_case"
            | "бесплатный_кейс" | "бесплатныйкейс" | "бк" | "бонусный_кейс" | "бонусныйкейс"
            | "бесплатный кейс" | "бонусный кейс" | "бесплатный кейс свинок" | "бк свинок"
            | "/free_case" | "/freecase" | "/bonus_case" | "/bonuscase" | "/daily_case"
            | "/бесплатный_кейс" | "/бесплатныйкейс" | "/бк" | "/бонусный_кейс" | "/бонусныйкейс"
            | "/бесплатный кейс" | "/бонусный кейс"
    )
}

pub async fn cmd_card_help(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if let Err(left) = check_cd(state, chat_id, user.id, "help_cmd") {
        let _ = bot
            .send_html(chat_id, format!("⏳ Гайд на КД: подождите <b>{}</b>.", fmt_seconds(left)))
            .await;
        return;
    }
    trigger_cd(state, chat_id, user.id, "help_cmd");
    let kb = InlineKeyboardBuilder::new()
        .button("🛒 Магазин кейсов", format!("card_shop_back_{}", user.id))
        .button("🎒 Моя Коллекция", format!("card_page_0_all_{}", user.id))
        .button("❌ Закрыть", format!("card_close_{}", user.id))
        .adjust_rows(&[2, 1])
        .as_markup();
    let _ = bot
        .send_message(
            SendMessageParams::new(chat_id, build_guide_text(Some(&player_mention(user))))
                .markup(Some(kb)),
        )
        .await;
}

pub async fn cmd_reset_free_case(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    if user.id != state.config.creator_id && !state.config.creator_ids.contains(&user.id) {
        let _ = bot
            .send_html(message.chat.id, "❌ Доступно только Создателю бота.")
            .await;
        return;
    }
    let chat_id = message.chat.id;
    let (target_id, target_mention) = if let Some(rep) = &message.reply_to_message {
        if let Some(tu) = &rep.from {
            (tu.id, player_mention(tu))
        } else {
            (user.id, player_mention(user))
        }
    } else if let Some(arg) = raw_args.split_whitespace().next() {
        if let Ok(uid) = arg.parse::<i64>() {
            (uid, format!("<a href=\"tg://user?id={uid}\">Юзер {uid}</a>"))
        } else if let Some(uid) = state.user_mgr.find_user_by_username(chat_id, arg).await {
            (uid, format!("<a href=\"tg://user?id={uid}\">@{}</a>", escape_html(arg.trim_start_matches('@'))))
        } else {
            (user.id, player_mention(user))
        }
    } else {
        (user.id, player_mention(user))
    };

    let _ = state
        .user_mgr
        .update_user_field(chat_id, target_id, "last_free_card_case_ts", json!(0))
        .await;
    let _ = bot
        .send_html(
            chat_id,
            format!(
                "⚡️ <b>Сброс выполнен!</b>\n\n\
                 Кулдаун бесплатного кейса для {target_mention} обнулён! Команда <code>/бк</code> доступна прямо сейчас."
            ),
        )
        .await;
}

pub async fn cmd_free_case(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let mention = player_mention(user);
    if state.active_card_openings.contains(&(chat_id, user_id)) {
        return;
    }
    if let Err(left) = check_cd(state, chat_id, user_id, "free_case_spam") {
        let _ = bot
            .send_html(
                chat_id,
                format!("⏳ Не спамьте <code>/бк</code>! Попробуйте через <b>{}</b>.", fmt_seconds(left)),
            )
            .await;
        return;
    }

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
    let guard = lock.lock().await;
    if state.active_card_openings.contains(&(chat_id, user_id)) {
        return;
    }
    let Ok(mut data) = state
        .user_mgr
        .get_user_data_locked(eff_cid, user_id, Some(&user.full_name()), user.username.as_deref())
        .await
    else {
        return;
    };
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }

    let last_ts = data
        .get("last_free_card_case_ts")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let now = now_secs();
    if last_ts > 0.0 && now - last_ts < 43_200.0 {
        drop(guard);
        let rem = (43_200.0 - (now - last_ts)) as i64;
        trigger_cd(state, chat_id, user_id, "free_case_spam");
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "{mention}, ⏳ Бесплатный кейс будет доступен через {}ч {}мин!",
                    rem / 3600,
                    (rem % 3600) / 60
                ),
            )
            .await;
        return;
    }

    let pity_count = data.get("card_pity").and_then(|v| v.as_i64()).unwrap_or(0);
    let Some((card_id, triggered_pity)) = roll_card_from_case(state, &CASES[0], user_id, pity_count) else {
        return;
    };
    let mut mc = data
        .get("meme_cards")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let prev_cnt = mc.get(&card_id).and_then(|v| v.as_i64()).unwrap_or(0);
    let was_owned = prev_cnt > 0;
    mc.insert(card_id.clone(), json!(prev_cnt + 1));

    let rarity = catalog().by_id[&card_id].rarity;
    let new_pity = if triggered_pity || matches!(rarity, "LEGENDARY" | "MYTHIC" | "SECRET") {
        0
    } else {
        pity_count + 1
    };
    let gained_shards = if was_owned {
        rarity_meta(rarity).shards
    } else {
        0
    };
    let cur_shards = data.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0);
    let opened = data.get("opened_cases_count").and_then(|v| v.as_i64()).unwrap_or(0);
    let lvl = get_card_level(&data, &card_id);
    let is_fav = data.get("favorite_card_id").and_then(|v| v.as_str()) == Some(card_id.as_str());

    data["last_free_card_case_ts"] = json!(now);
    data["meme_cards"] = Value::Object(mc);
    data["opened_cases_count"] = json!(opened + 1);
    data["card_pity"] = json!(new_pity);
    if gained_shards > 0 {
        data["card_shards"] = json!(cur_shards + gained_shards);
    }

    state.user_mgr.set_in_cache(eff_cid, user_id, data).await;
    state.user_mgr.mark_dirty(eff_cid, user_id);
    state.active_card_openings.insert((chat_id, user_id));
    trigger_cd(state, chat_id, user_id, "case_open");
    drop(guard);
    let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

    let slides = build_animation_slides(&mention, rarity);
    if let Ok(sent) = bot.send_html(chat_id, &slides[0]).await {
        let delay = anim_delay();
        for s in &slides[1..] {
            tokio::time::sleep(delay).await;
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(chat_id, sent.message_id, s))
                .await;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
        let _ = bot.delete_message(chat_id, sent.message_id).await;
    }

    let caption = build_drop_caption(
        "🎁 <b>БЕСПЛАТНЫЙ КЕЙС (12ч) ОТКРЫТ!</b>",
        &mention,
        &card_id,
        was_owned,
        gained_shards,
        new_pity,
        triggered_pity,
        lvl,
    );
    let kb = build_card_caption_markup(&card_id, user_id, is_fav, false, 0);
    send_card_message(state, bot, chat_id, &card_id, &caption, Some(&kb)).await;
    state.active_card_openings.remove(&(chat_id, user_id));
}

pub async fn cmd_cases(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if let Err(left) = check_cd(state, chat_id, user.id, "shop_cmd") {
        let _ = bot
            .send_html(chat_id, format!("⏳ Магазин кейсов на КД: подождите <b>{}</b>.", fmt_seconds(left)))
            .await;
        return;
    }
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user.id, Some(&user.full_name()), user.username.as_deref())
        .await
    else {
        return;
    };
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }
    trigger_cd(state, chat_id, user.id, "shop_cmd");
    let _ = bot
        .send_message(
            SendMessageParams::new(chat_id, build_shop_text(&data, &player_mention(user)))
                .markup(Some(build_shop_keyboard(user.id))),
        )
        .await;
}

pub async fn cmd_forge(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if let Err(left) = check_cd(state, chat_id, user.id, "craft") {
        let _ = bot
            .send_html(chat_id, format!("⏳ Кузница остывает: подождите <b>{}</b>.", fmt_seconds(left)))
            .await;
        return;
    }
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user.id, Some(&user.full_name()), user.username.as_deref())
        .await
    else {
        return;
    };
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }
    trigger_cd(state, chat_id, user.id, "craft");
    let _ = bot
        .send_message(
            SendMessageParams::new(chat_id, build_forge_text(&data, Some(&player_mention(user))))
                .markup(Some(build_forge_keyboard(user.id))),
        )
        .await;
}

fn build_forge_text(data: &Value, mention: Option<&str>) -> String {
    let shards = data.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0);
    let mc = data.get("meme_cards").and_then(|v| v.as_object());
    let cat = catalog();
    let owner_line = mention
        .map(|m| format!("👤 Мастер • {m}\n"))
        .unwrap_or_default();
    let mut lines = vec![
        "🔨 <b>КУЗНИЦА КАРТОЧЕК</b> 🔨".to_string(),
        "┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈".to_string(),
        format!("{owner_line}🧀 Сырные Осколки: <b>{}</b>\n", fmt_num(shards)),
        format!(
            "<i>Дубликаты дают осколки. Здесь можно выковать <b>ещё не открытую</b> карту! \
             А в /card_info можно <b>⬆️ Закалить</b> уже открытую карту (за дубликат + осколки).</i>\n"
        ),
    ];
    for r in ["COMMON", "UNCOMMON", "RARE", "EPIC", "LEGENDARY", "MYTHIC"] {
        let cost = craft_cost(r).unwrap_or(0);
        let missing = cat
            .by_rarity
            .get(r)
            .map(|pool| {
                pool.iter()
                    .filter(|cid| {
                        mc.and_then(|m| m.get(*cid))
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0)
                            <= 0
                    })
                    .count()
            })
            .unwrap_or(0);
        let status = if missing > 0 {
            format!("осталось {missing} шт.")
        } else {
            "✅ все собраны".to_string()
        };
        let m = rarity_meta(r);
        lines.push(format!(
            "{} <b>{}</b> — <b>{cost}</b> 🧀 ({status})",
            m.emoji, m.name
        ));
    }
    lines.join("\n")
}

fn build_forge_keyboard(user_id: i64) -> InlineKeyboardMarkup {
    let mut b = InlineKeyboardBuilder::new();
    for r in ["COMMON", "UNCOMMON", "RARE", "EPIC", "LEGENDARY", "MYTHIC"] {
        let m = rarity_meta(r);
        let cost = craft_cost(r).unwrap_or(0);
        b = b.button(
            format!("{} {} ({cost} 🧀)", m.emoji, m.name),
            format!("card_craft_{r}_{user_id}"),
        );
    }
    b.button("🛒 В Магазин", format!("card_shop_back_{user_id}"))
        .button("🎒 Коллекция", format!("card_page_0_all_{user_id}"))
        .button("📖 Гайд", format!("card_guide_{user_id}"))
        .button("❌ Закрыть", format!("card_close_{user_id}"))
        .adjust_rows(&[2, 2, 2, 2, 2])
        .as_markup()
}

pub async fn cmd_cards(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if let Err(left) = check_cd(state, chat_id, user.id, "collection_cmd") {
        let _ = bot
            .send_html(chat_id, format!("⏳ Коллекция на КД: подождите <b>{}</b>.", fmt_seconds(left)))
            .await;
        return;
    }
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user.id, Some(&user.full_name()), user.username.as_deref())
        .await
    else {
        return;
    };
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }
    trigger_cd(state, chat_id, user.id, "collection_cmd");
    let (text, kb) = render_collection_view(&data, 0, "all", user.id, Some(&player_mention(user)));
    let _ = bot
        .send_message(SendMessageParams::new(chat_id, text).markup(Some(kb)))
        .await;
}

pub async fn cmd_sets(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if let Err(left) = check_cd(state, chat_id, user.id, "collection_cmd") {
        let _ = bot
            .send_html(chat_id, format!("⏳ Подождите <b>{}</b>.", fmt_seconds(left)))
            .await;
        return;
    }
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user.id, Some(&user.full_name()), user.username.as_deref())
        .await
    else {
        return;
    };
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }
    trigger_cd(state, chat_id, user.id, "collection_cmd");
    let (text, kb) = build_sets_view(&data, user.id, &player_mention(user));
    let _ = bot
        .send_message(SendMessageParams::new(chat_id, text).markup(Some(kb)))
        .await;
}

fn build_sets_view(data: &Value, user_id: i64, mention: &str) -> (String, InlineKeyboardMarkup) {
    let mc = data.get("meme_cards").and_then(|v| v.as_object());
    let claimed: Vec<&str> = data
        .get("claimed_card_sets")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();

    let mut lines = vec![
        "📚 <b>ТЕМАТИЧЕСКИЕ СЕТЫ КАРТОЧЕК</b>".to_string(),
        format!("👤 Игрок • {mention}"),
        "┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n".to_string(),
    ];
    let mut b = InlineKeyboardBuilder::new();
    let mut claim_buttons = 0_usize;

    for s in CARD_SETS {
        let have = s
            .cards
            .iter()
            .filter(|cid| {
                mc.and_then(|m| m.get(**cid))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0)
                    > 0
            })
            .count();
        let total = s.cards.len();
        let bar = make_progress_bar(have as i64, total as i64, 8);
        let status = if claimed.contains(&s.id) {
            format!("✅ Награда получена (+{} 🧀)", s.reward_shards)
        } else if have == total {
            b = b.button(
                format!("🎁 Забрать: {} (+{} 🧀)", s.name, s.reward_shards),
                format!("card_setclaim_{}_{user_id}", s.id),
            );
            claim_buttons += 1;
            format!("🎁 Готово! (+{} 🧀)", s.reward_shards)
        } else {
            format!("{have}/{total} (приз +{} 🧀)", s.reward_shards)
        };
        let nums: Vec<String> = s
            .cards
            .iter()
            .map(|c| format!("№{}", c.strip_prefix("meme_").unwrap_or(c)))
            .collect();
        lines.push(format!(
            "<b>{}</b> [{bar}] <b>{status}</b>\n<i>Карты: {}</i>\n",
            s.name,
            nums.join(", ")
        ));
    }

    b = b
        .button("🎒 Коллекция", format!("card_page_0_all_{user_id}"))
        .button("❌ Закрыть", format!("card_close_{user_id}"));
    let mut layout = vec![1; claim_buttons];
    layout.push(2);
    (lines.join("\n"), b.adjust_rows(&layout).as_markup())
}

fn filter_label(flt: &str) -> &'static str {
    match flt {
        "owned" => "Открытые",
        "missing" => "Неоткрытые",
        "top" => "Редкие+",
        _ => "Все",
    }
}

fn render_collection_view(
    data: &Value,
    page_req: usize,
    flt: &str,
    user_id: i64,
    mention: Option<&str>,
) -> (String, InlineKeyboardMarkup) {
    let cat = catalog();
    let mc = data.get("meme_cards").and_then(|v| v.as_object());
    let opened_count = mc
        .map(|m| m.values().filter(|v| v.as_i64().unwrap_or(0) > 0).count())
        .unwrap_or(0);
    let bonuses = get_user_meme_bonuses(data);
    let total_mult = (bonuses.multiplier * 100.0 * 10.0).round() / 10.0;
    let total_flat = bonuses.flat;
    let shards = data.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0);
    let fav_id = data.get("favorite_card_id").and_then(|v| v.as_str());

    let filtered_keys: Vec<&String> = cat
        .sorted_keys
        .iter()
        .filter(|k| {
            let cnt = mc.and_then(|m| m.get(*k)).and_then(|v| v.as_i64()).unwrap_or(0);
            match flt {
                "owned" => cnt > 0,
                "missing" => cnt <= 0,
                "top" => matches!(
                    cat.by_id[*k].rarity,
                    "RARE" | "EPIC" | "LEGENDARY" | "MYTHIC" | "SECRET"
                ),
                _ => true,
            }
        })
        .collect();

    let total_pages = filtered_keys.len().div_ceil(PAGE_SIZE).max(1);
    let page = page_req.min(total_pages - 1);
    let start = page * PAGE_SIZE;
    let end = (start + PAGE_SIZE).min(filtered_keys.len());

    let progress_bar = make_progress_bar(opened_count as i64, TOTAL_CARDS as i64, 10);
    let pct = ((opened_count as f64 / TOTAL_CARDS as f64) * 1000.0).round() / 10.0;
    let rarity_summary: Vec<String> = RARITY_ORDER
        .iter()
        .map(|&r| {
            let owned_r = cat
                .by_rarity
                .get(r)
                .map(|pool| {
                    pool.iter()
                        .filter(|cid| {
                            mc.and_then(|m| m.get(*cid))
                                .and_then(|v| v.as_i64())
                                .unwrap_or(0)
                                > 0
                        })
                        .count()
                })
                .unwrap_or(0);
            format!("{}{owned_r}", rarity_meta(r).emoji)
        })
        .collect();

    let owner_line = mention
        .map(|m| format!("👤 Владелец • {m}\n"))
        .unwrap_or_default();
    let mut lines = vec![
        "🎒 <b>КОЛЛЕКЦИЯ КАРТОЧЕК</b> 🎒".to_string(),
        "┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈".to_string(),
        format!("{owner_line}[{progress_bar}] <b>{opened_count}/{TOTAL_CARDS}</b> ({pct}%)"),
        format!("🏷 {}", rarity_summary.join(" ")),
        format!("📈 Бонус: <b>+{total_mult}%</b> к /bonus | <b>+{}</b> сыр./день", fmt_num(total_flat)),
        format!(
            "🧀 Осколки: <b>{}</b> | 📦 Кейсов: <b>{}</b>",
            fmt_num(shards),
            data.get("opened_cases_count").and_then(|v| v.as_i64()).unwrap_or(0)
        ),
    ];
    if let Some(fid) = fav_id {
        if let Some(fc) = cat.by_id.get(fid) {
            lines.push(format!("⭐️ Витрина: <b>{}</b>", fc.name));
        }
    }
    lines.push("┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈".to_string());
    lines.push(format!(
        "🔎 Фильтр: <b>{}</b> • Стр. <b>{}/{total_pages}</b>:",
        filter_label(flt),
        page + 1
    ));

    if filtered_keys[start..end].is_empty() {
        lines.push("\n<i>По этому фильтру карточек пока нет.</i>".to_string());
    } else {
        for key in &filtered_keys[start..end] {
            let card = &cat.by_id[*key];
            let num = key.strip_prefix("meme_").unwrap_or(key);
            let count = mc.and_then(|m| m.get(*key)).and_then(|v| v.as_i64()).unwrap_or(0);
            let rm = rarity_meta(card.rarity);
            if count > 0 {
                let lvl = get_card_level(data, key);
                let lvl_str = if lvl > 1 {
                    format!(" [Ур.{lvl}]")
                } else {
                    String::new()
                };
                let mut parts = Vec::new();
                let mp = (card.bonus_multiplier * 100.0 * 10.0).round() / 10.0;
                if mp > 0.0 {
                    parts.push(format!("+{mp}%"));
                }
                if card.bonus_flat > 0 {
                    parts.push(format!("+{} сыр.", fmt_num(card.bonus_flat)));
                }
                lines.push(format!(
                    "▪️ {num}. {} <b>{}</b>{lvl_str} — <b>{count} шт.</b> ({})",
                    rm.emoji,
                    card.name,
                    parts.join(" / ")
                ));
            } else {
                lines.push(format!(
                    "▪️ {num}. 🔒 <i>Не открыто</i> ({} {})",
                    rm.emoji, rm.name
                ));
            }
        }
    }
    lines.push(format!(
        "\n💡 <code>/card_info [1-{TOTAL_CARDS} или название]</code> — осмотр и закалка"
    ));

    let uid_s = format!("_{user_id}");
    let mut b = InlineKeyboardBuilder::new();
    if page > 0 {
        b = b.button("⬅️ Назад", format!("card_page_{}_{flt}{uid_s}", page - 1));
    } else {
        b = b.button("🛑 Начало", "none");
    }
    b = b.button("❌ Закрыть", format!("card_close{uid_s}"));
    if page + 1 < total_pages {
        b = b.button("Вперёд ➡️", format!("card_page_{}_{flt}{uid_s}", page + 1));
    } else {
        b = b.button("🛑 Конец", "none");
    }
    for (fk, fl) in [
        ("all", "Все"),
        ("owned", "Открытые"),
        ("missing", "Неоткрытые"),
        ("top", "Редкие+"),
    ] {
        let mark = if fk == flt { "• " } else { "" };
        b = b.button(format!("{mark}{fl}"), format!("card_page_0_{fk}{uid_s}"));
    }
    b = b
        .button("🛒 Кейсы", format!("card_shop_back{uid_s}"))
        .button("🔨 Кузница", format!("card_forge{uid_s}"))
        .button("📚 Сеты", format!("card_sets{uid_s}"))
        .button("📖 Гайд", format!("card_guide{uid_s}"));

    (lines.join("\n"), b.adjust_rows(&[3, 4, 2, 2]).as_markup())
}

pub async fn cmd_card_info(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    if let Err(left) = check_cd(state, chat_id, user.id, "card_info") {
        let _ = bot
            .send_html(
                chat_id,
                format!("⏳ Анти-спам КД на просмотр карт: подождите <b>{}</b>.", fmt_seconds(left)),
            )
            .await;
        return;
    }
    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user.id, Some(&user.full_name()), user.username.as_deref())
        .await
    else {
        return;
    };
    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        return;
    }
    let query = raw_args.trim();
    if query.is_empty() {
        let _ = bot
            .send_html(
                chat_id,
                format!("Укажите номер или часть названия: <code>/card_info [1-{TOTAL_CARDS}]</code> или <code>/card_info дракон</code>"),
            )
            .await;
        return;
    }

    let cat = catalog();
    let card_key = if let Ok(n) = query.parse::<usize>() {
        let cand = format!("meme_{n}");
        if cat.by_id.contains_key(&cand) {
            Some(cand)
        } else {
            None
        }
    } else {
        let q_low = query.to_lowercase();
        cat.sorted_keys
            .iter()
            .find(|k| cat.by_id[*k].name.to_lowercase().contains(&q_low))
            .cloned()
    };

    let Some(card_key) = card_key else {
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "Карточка «<b>{}</b>» не найдена. Введите номер от 1 до {TOTAL_CARDS} или слово из названия.",
                    escape_html(query)
                ),
            )
            .await;
        return;
    };

    trigger_cd(state, chat_id, user.id, "card_info");
    let card = &cat.by_id[&card_key];
    let card_num = card_key.strip_prefix("meme_").unwrap_or(&card_key);
    let count = data
        .get("meme_cards")
        .and_then(|v| v.get(&card_key))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let lvl = get_card_level(&data, &card_key);
    let r = rarity_meta(card.rarity);
    let stars = get_rarity_stars(card.rarity);

    let (status_str, markup) = if count > 0 {
        let is_fav = data.get("favorite_card_id").and_then(|v| v.as_str()) == Some(card_key.as_str());
        let can_temper = count >= 2 && lvl < MAX_CARD_LEVEL;
        let t_cost = if can_temper {
            get_temper_cost(card.rarity, lvl)
        } else {
            0
        };
        (
            format!("🎒 В инвентаре • <b>{count} шт.</b>"),
            Some(build_card_caption_markup(&card_key, user.id, is_fav, can_temper, t_cost)),
        )
    } else {
        let sources: Vec<&str> = CASES
            .iter()
            .filter(|c| c.chances.iter().any(|(cr, _)| *cr == card.rarity))
            .map(|c| c.name)
            .take(3)
            .collect();
        let src_hint = if sources.is_empty() {
            "тайных источниках".to_string()
        } else {
            sources.join(", ")
        };
        let craft_hint = craft_cost(card.rarity)
            .map(|c| format!(" или в <code>/forge</code> ({c} 🧀)"))
            .unwrap_or_default();
        (
            format!("🔒 <i>Не открыта</i>\n💡 Где взять: {src_hint}{craft_hint}"),
            None,
        )
    };

    let text = format!(
        "🃏 «<b>{}</b>» (№{card_num})\n👤 Осматривает • {}\n┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n\
         💎 Редкость • {} <b>{}</b> <code>[{stars}]</code>\n📜 Описание • <i>{}</i>\n\n\
         {}\n{status_str}",
        card.name,
        player_mention(user),
        r.emoji,
        r.name,
        card.description,
        format_card_bonuses(card, lvl),
    );
    send_card_message(state, bot, chat_id, &card_key, &text, markup.as_ref()).await;
}

fn pick_best_or_fav_card(data: &Value) -> Option<String> {
    let cat = catalog();
    let mc = data.get("meme_cards").and_then(|v| v.as_object())?;
    let owned: Vec<String> = mc
        .iter()
        .filter(|(k, v)| v.as_i64().unwrap_or(0) > 0 && cat.by_id.contains_key(*k))
        .map(|(k, _)| k.clone())
        .collect();
    if owned.is_empty() {
        return None;
    }
    if let Some(fav) = data.get("favorite_card_id").and_then(|v| v.as_str()) {
        if owned.iter().any(|c| c == fav) {
            return Some(fav.to_string());
        }
    }
    owned.into_iter().max_by_key(|cid| {
        let lvl = get_card_level(data, cid);
        get_effective_power(&cat.by_id[cid], lvl)
    })
}

pub async fn cmd_card_duel(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let now = now_secs();
    state.active_card_duels.retain(|_, d| d.expires_at > now);

    if let Err(left) = check_cd(state, chat_id, user.id, "duel") {
        let _ = bot
            .send_html(chat_id, format!("⏳ Дуэли на КД: подождите <b>{}</b>.", fmt_seconds(left)))
            .await;
        return;
    }
    let Some(reply) = &message.reply_to_message else {
        let _ = bot
            .send_html(
                chat_id,
                "⚔️ Ответьте на сообщение игрока командой <code>/card_duel</code>, чтобы вызвать его на битву карт!",
            )
            .await;
        return;
    };
    let Some(target) = &reply.from else { return };
    if target.is_bot || target.id == user.id {
        let _ = bot
            .send_html(chat_id, "❌ Нельзя вызвать на дуэль бота или самого себя.")
            .await;
        return;
    }

    let Ok(p1_data) = state
        .user_mgr
        .get_user_data(chat_id, user.id, Some(&user.full_name()), user.username.as_deref())
        .await
    else {
        return;
    };
    let Ok(p2_data) = state
        .user_mgr
        .get_user_data(chat_id, target.id, Some(&target.full_name()), target.username.as_deref())
        .await
    else {
        return;
    };
    if p1_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false)
        || p2_data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false)
    {
        return;
    }

    let p1_mention = player_mention(user);
    let p2_mention = player_mention(target);
    if pick_best_or_fav_card(&p1_data).is_none() {
        let _ = bot
            .send_html(chat_id, "У вас нет ни одной карты! Откройте <code>/бк</code> или <code>/cases</code>.")
            .await;
        return;
    }
    if pick_best_or_fav_card(&p2_data).is_none() {
        let _ = bot
            .send_html(chat_id, format!("У {p2_mention} пока нет ни одной карты для дуэли."))
            .await;
        return;
    }

    trigger_cd(state, chat_id, user.id, "duel");
    let duel_id = format!("{}_{}_{}", user.id, target.id, now as i64);
    state.active_card_duels.insert(
        duel_id.clone(),
        CardDuel {
            chat_id,
            p1_id: user.id,
            p1_mention: p1_mention.clone(),
            p2_id: target.id,
            p2_mention: p2_mention.clone(),
            expires_at: now + 90.0,
        },
    );

    let kb = InlineKeyboardBuilder::new()
        .button("⚔️ Принять бой!", format!("cduel_acc_{duel_id}"))
        .button("🏃 Отказаться", format!("cduel_dec_{duel_id}"))
        .adjust(2)
        .as_markup();
    let _ = bot
        .send_message(
            SendMessageParams::new(
                chat_id,
                format!(
                    "⚔️ <b>ВЫЗОВ НА КАРТОЧНУЮ ДУЭЛЬ!</b>\n┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n\
                     {p1_mention} вызывает {p2_mention} на битву свинок!\n\
                     🏆 Награда победителю: <b>+15 🧀 Сырных Осколков</b>\n\
                     <i>Сражаются карты с Витрины (учитывается уровень закалки).</i>"
                ),
            )
            .markup(Some(kb)),
        )
        .await;
}

async fn safe_edit_or_replace(
    bot: &BotClient,
    msg: &Message,
    text: String,
    kb: InlineKeyboardMarkup,
) {
    let chat_id = msg.chat.id;
    let has_photo = msg
        .photo
        .as_ref()
        .and_then(|v| v.as_array())
        .is_some_and(|p| !p.is_empty());
    if !has_photo
        && bot
            .edit_message_text(
                EditMessageTextParams::new(chat_id, msg.message_id, &text)
                    .markup(Some(kb.clone())),
            )
            .await
            .is_ok()
    {
        return;
    }
    if has_photo {
        let _ = bot.delete_message(chat_id, msg.message_id).await;
    }
    let _ = bot
        .send_message(SendMessageParams::new(chat_id, text).markup(Some(kb)))
        .await;
}

pub async fn handle_cards_callback(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data_str = cb.data.as_deref().unwrap_or("");
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let mention = player_mention(&cb.from);

    if data_str == "none" {
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if data_str.starts_with("card_close") {
        if let Some((_, right)) = data_str.rsplit_once('_') {
            if let Ok(oid) = right.parse::<i64>() {
                if user_id != oid {
                    let _ = bot
                        .answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню!"), true)
                        .await;
                    return;
                }
            }
        }
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if data_str.starts_with("cduel_") {
        let parts: Vec<&str> = data_str.splitn(3, '_').collect();
        if parts.len() < 3 {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        }
        let (action, duel_id) = (parts[1], parts[2]);
        let Some(duel) = state.active_card_duels.get(duel_id).map(|v| v.clone()) else {
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    "⌛️ Вызов на карточную дуэль истёк.",
                ))
                .await;
            let _ = bot
                .answer_callback_query(&cb.id, Some("Время вышло."), false)
                .await;
            return;
        };
        if now_secs() > duel.expires_at {
            state.active_card_duels.remove(duel_id);
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    "⌛️ Вызов на карточную дуэль истёк.",
                ))
                .await;
            let _ = bot
                .answer_callback_query(&cb.id, Some("Время вышло."), false)
                .await;
            return;
        }
        if user_id != duel.p2_id {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Вызов адресован другому игроку!"), true)
                .await;
            return;
        }
        let Some((_, duel)) = state.active_card_duels.remove(duel_id) else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⌛️ Дуэль уже обработана."), true)
                .await;
            return;
        };
        if action == "dec" {
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    format!("🏃 {} уклонился от карточной дуэли.", duel.p2_mention),
                ))
                .await;
            let _ = bot
                .answer_callback_query(&cb.id, Some("Вы отказались."), false)
                .await;
            return;
        }

        let Ok(p1_data) = state.user_mgr.get_user_data(duel.chat_id, duel.p1_id, None, None).await else {
            return;
        };
        let Ok(p2_data) = state.user_mgr.get_user_data(duel.chat_id, duel.p2_id, None, None).await else {
            return;
        };
        let Some(c1_id) = pick_best_or_fav_card(&p1_data) else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Не найдены карты для боя."), true)
                .await;
            return;
        };
        let Some(c2_id) = pick_best_or_fav_card(&p2_data) else {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Не найдены карты для боя."), true)
                .await;
            return;
        };

        let cat = catalog();
        let c1 = &cat.by_id[&c1_id];
        let c2 = &cat.by_id[&c2_id];
        let l1 = get_card_level(&p1_data, &c1_id);
        let l2 = get_card_level(&p2_data, &c2_id);
        let p1_eff = get_effective_power(c1, l1) as f64;
        let p2_eff = get_effective_power(c2, l2) as f64;
        let (roll1, roll2) = {
            let mut rng = rand::thread_rng();
            (
                (p1_eff * rng.gen_range(0.85..=1.25)) as i64,
                (p2_eff * rng.gen_range(0.85..=1.25)) as i64,
            )
        };
        let max_roll = roll1.max(roll2).max(1);
        let bar1 = make_progress_bar(roll1, max_roll, 8);
        let bar2 = make_progress_bar(roll2, max_roll, 8);
        let (winner_id, winner_mention, winner_data) = if roll1 >= roll2 {
            (duel.p1_id, &duel.p1_mention, &p1_data)
        } else {
            (duel.p2_id, &duel.p2_mention, &p2_data)
        };
        let new_shards = winner_data.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0) + 15;
        let _ = state
            .user_mgr
            .update_user_field(duel.chat_id, winner_id, "card_shards", json!(new_shards))
            .await;

        let l1_tag = if l1 > 1 { format!(" [Ур.{l1}]") } else { String::new() };
        let l2_tag = if l2 > 1 { format!(" [Ур.{l2}]") } else { String::new() };
        let res_txt = format!(
            "⚔️ <b>ИТОГИ КАРТОЧНОЙ ДУЭЛИ</b> ⚔️\n┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n\
             👤 {}\n   {} {}{l1_tag}\n   [{bar1}] <b>{roll1} ⚡</b>\n\n\
             👤 {}\n   {} {}{l2_tag}\n   [{bar2}] <b>{roll2} ⚡</b>\n┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n\
             🏆 Победил(а) {winner_mention}!\n🎁 Приз: <b>+15 🧀 Сырных Осколков</b>",
            duel.p1_mention,
            rarity_meta(c1.rarity).emoji,
            c1.name,
            duel.p2_mention,
            rarity_meta(c2.rarity).emoji,
            c2.name
        );
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, res_txt))
            .await;
        let _ = bot
            .answer_callback_query(&cb.id, Some("Бой завершён!"), false)
            .await;
        return;
    }

    if data_str.starts_with("open_free_case_cb") {
        if let Some(uid_str) = data_str.strip_prefix("open_free_case_cb_") {
            if let Ok(oid) = uid_str.parse::<i64>() {
                if user_id != oid {
                    let _ = bot
                        .answer_callback_query(&cb.id, Some("⚠️ Это не ваша кнопка!"), true)
                        .await;
                    return;
                }
            }
        }
        if state.active_card_openings.contains(&(chat_id, user_id)) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⏳ Кейс уже открывается!"), false)
                .await;
            return;
        }
        if let Err(left) = check_cd(state, chat_id, user_id, "callback") {
            let _ = bot
                .answer_callback_query(&cb.id, Some(&format!("⏳ Не так быстро ({})", fmt_seconds(left))), false)
                .await;
            return;
        }
        trigger_cd(state, chat_id, user_id, "callback");

        let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let guard = lock.lock().await;
        let Ok(mut data) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
            return;
        };
        if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
            let _ = bot.answer_callback_query(&cb.id, Some("Вы забанены."), true).await;
            return;
        }
        let last_ts = data
            .get("last_free_card_case_ts")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let now = now_secs();
        if last_ts > 0.0 && now - last_ts < 43_200.0 {
            let rem = (43_200.0 - (now - last_ts)) as i64;
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some(&format!("⏳ Бесплатный кейс будет доступен через {}ч {}мин!", rem / 3600, (rem % 3600) / 60)),
                    true,
                )
                .await;
            return;
        }

        let pity_count = data.get("card_pity").and_then(|v| v.as_i64()).unwrap_or(0);
        let Some((card_id, triggered_pity)) = roll_card_from_case(state, &CASES[0], user_id, pity_count) else {
            return;
        };
        let mut mc = data
            .get("meme_cards")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let prev_cnt = mc.get(&card_id).and_then(|v| v.as_i64()).unwrap_or(0);
        let was_owned = prev_cnt > 0;
        mc.insert(card_id.clone(), json!(prev_cnt + 1));

        let rarity = catalog().by_id[&card_id].rarity;
        let new_pity = if triggered_pity || matches!(rarity, "LEGENDARY" | "MYTHIC" | "SECRET") {
            0
        } else {
            pity_count + 1
        };
        let gained_shards = if was_owned {
            rarity_meta(rarity).shards
        } else {
            0
        };
        let cur_shards = data.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0);
        let opened = data.get("opened_cases_count").and_then(|v| v.as_i64()).unwrap_or(0);
        let lvl = get_card_level(&data, &card_id);
        let is_fav = data.get("favorite_card_id").and_then(|v| v.as_str()) == Some(card_id.as_str());

        data["last_free_card_case_ts"] = json!(now);
        data["meme_cards"] = Value::Object(mc);
        data["opened_cases_count"] = json!(opened + 1);
        data["card_pity"] = json!(new_pity);
        if gained_shards > 0 {
            data["card_shards"] = json!(cur_shards + gained_shards);
        }
        state.user_mgr.set_in_cache(eff_cid, user_id, data).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        state.active_card_openings.insert((chat_id, user_id));
        trigger_cd(state, chat_id, user_id, "case_open");
        drop(guard);
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

        let _ = bot
            .answer_callback_query(&cb.id, Some("Открываем бесплатный кейс..."), false)
            .await;
        let slides = build_animation_slides(&mention, rarity);
        let delay = anim_delay();
        for s in slides {
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, s))
                .await;
            tokio::time::sleep(delay).await;
        }
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let caption = build_drop_caption(
            "🎁 <b>БЕСПЛАТНЫЙ КЕЙС (12ч) ОТКРЫТ!</b>",
            &mention,
            &card_id,
            was_owned,
            gained_shards,
            new_pity,
            triggered_pity,
            lvl,
        );
        let kb = build_card_caption_markup(&card_id, user_id, is_fav, false, 0);
        send_card_message(state, bot, chat_id, &card_id, &caption, Some(&kb)).await;
        state.active_card_openings.remove(&(chat_id, user_id));
        return;
    }

    if let Some(raw) = data_str.strip_prefix("card_buy_") {
        let (case_id, owner) = if let Some((l, r)) = raw.rsplit_once('_') {
            if let Ok(oid) = r.parse::<i64>() {
                (l, Some(oid))
            } else {
                (raw, None)
            }
        } else {
            (raw, None)
        };
        if owner.is_some_and(|oid| oid != user_id) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню кейсов!"), true)
                .await;
            return;
        }
        let Some(case_def) = CASES.iter().find(|c| c.id == case_id) else {
            let _ = bot.answer_callback_query(&cb.id, Some("Кейс не найден."), true).await;
            return;
        };
        if state.active_card_openings.contains(&(chat_id, user_id)) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⏳ Предыдущий кейс ещё открывается!"), false)
                .await;
            return;
        }
        if let Err(left) = check_cd(state, chat_id, user_id, "case_open") {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some(&format!("⏳ КД на открытие кейсов: осталось {}!", fmt_seconds(left))),
                    true,
                )
                .await;
            return;
        }

        let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let guard = lock.lock().await;
        let Ok(mut data) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
            return;
        };
        if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
            let _ = bot.answer_callback_query(&cb.id, Some("Вы забанены."), true).await;
            return;
        }
        let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        if balance < case_def.price {
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some(&format!("Ошибка: Недостаточно средств! Требуется {} сыр.", case_def.price)),
                    true,
                )
                .await;
            return;
        }
        let pity_count = data.get("card_pity").and_then(|v| v.as_i64()).unwrap_or(0);
        let Some((card_id, triggered_pity)) = roll_card_from_case(state, case_def, user_id, pity_count) else {
            return;
        };
        let mut mc = data
            .get("meme_cards")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let prev_cnt = mc.get(&card_id).and_then(|v| v.as_i64()).unwrap_or(0);
        let was_owned = prev_cnt > 0;
        mc.insert(card_id.clone(), json!(prev_cnt + 1));

        let rarity = catalog().by_id[&card_id].rarity;
        let new_pity = if triggered_pity || matches!(rarity, "LEGENDARY" | "MYTHIC" | "SECRET") {
            0
        } else {
            pity_count + 1
        };
        let gained_shards = if was_owned {
            rarity_meta(rarity).shards
        } else {
            0
        };
        let cur_shards = data.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0);
        let opened = data.get("opened_cases_count").and_then(|v| v.as_i64()).unwrap_or(0);
        let lvl = get_card_level(&data, &card_id);
        let is_fav = data.get("favorite_card_id").and_then(|v| v.as_str()) == Some(card_id.as_str());

        data["balance"] = json!(balance - case_def.price);
        data["meme_cards"] = Value::Object(mc);
        data["opened_cases_count"] = json!(opened + 1);
        data["card_pity"] = json!(new_pity);
        if gained_shards > 0 {
            data["card_shards"] = json!(cur_shards + gained_shards);
        }
        state.user_mgr.set_in_cache(eff_cid, user_id, data).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        state.active_card_openings.insert((chat_id, user_id));
        trigger_cd(state, chat_id, user_id, "case_open");
        drop(guard);
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

        let _ = bot.answer_callback_query(&cb.id, Some("Открываем кейс..."), false).await;
        let slides = build_animation_slides(&mention, rarity);
        let delay = anim_delay();
        for s in slides {
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, s))
                .await;
            tokio::time::sleep(delay).await;
        }
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let caption = build_drop_caption(
            &format!("{} <b>ОТКРЫТ!</b>", case_def.name),
            &mention,
            &card_id,
            was_owned,
            gained_shards,
            new_pity,
            triggered_pity,
            lvl,
        );
        let kb = build_card_caption_markup(&card_id, user_id, is_fav, false, 0);
        send_card_message(state, bot, chat_id, &card_id, &caption, Some(&kb)).await;
        state.active_card_openings.remove(&(chat_id, user_id));
        return;
    }

    if data_str.starts_with("card_shop_back") {
        if let Some((_, right)) = data_str.rsplit_once('_') {
            if let Ok(oid) = right.parse::<i64>() {
                if user_id != oid {
                    let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню!"), true).await;
                    return;
                }
            }
        }
        let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
            return;
        };
        safe_edit_or_replace(
            bot,
            msg,
            build_shop_text(&data, &mention),
            build_shop_keyboard(user_id),
        )
        .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if data_str.starts_with("card_guide") {
        if let Some((_, right)) = data_str.rsplit_once('_') {
            if let Ok(oid) = right.parse::<i64>() {
                if user_id != oid {
                    let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню!"), true).await;
                    return;
                }
            }
        }
        let kb = InlineKeyboardBuilder::new()
            .button("🛒 В Магазин", format!("card_shop_back_{user_id}"))
            .button("🎒 Коллекция", format!("card_page_0_all_{user_id}"))
            .button("❌ Закрыть", format!("card_close_{user_id}"))
            .adjust_rows(&[2, 1])
            .as_markup();
        safe_edit_or_replace(bot, msg, build_guide_text(Some(&mention)), kb).await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if data_str.starts_with("card_forge") {
        if let Some((_, right)) = data_str.rsplit_once('_') {
            if let Ok(oid) = right.parse::<i64>() {
                if user_id != oid {
                    let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Это не ваша кузница!"), true).await;
                    return;
                }
            }
        }
        let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
            return;
        };
        safe_edit_or_replace(
            bot,
            msg,
            build_forge_text(&data, Some(&mention)),
            build_forge_keyboard(user_id),
        )
        .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if let Some(raw) = data_str.strip_prefix("card_craft_") {
        let parts: Vec<&str> = raw.split('_').collect();
        if parts.len() != 2 {
            return;
        }
        let Ok(oid) = parts[1].parse::<i64>() else { return };
        if user_id != oid {
            let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Это не ваша кузница!"), true).await;
            return;
        }
        let rarity = parts[0];
        let Some(cost) = craft_cost(rarity) else {
            let _ = bot.answer_callback_query(&cb.id, Some("Неизвестная редкость."), true).await;
            return;
        };
        if let Err(left) = check_cd(state, chat_id, user_id, "craft") {
            let _ = bot
                .answer_callback_query(&cb.id, Some(&format!("⏳ КД кузницы: {}", fmt_seconds(left))), true)
                .await;
            return;
        }

        let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
        let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
        let guard = lock.lock().await;
        let Ok(mut data) = state.user_mgr.get_user_data_locked(eff_cid, user_id, None, None).await else {
            return;
        };
        if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
            drop(guard);
            let _ = bot.answer_callback_query(&cb.id, Some("Вы забанены."), true).await;
            return;
        }
        let shards = data.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0);
        if shards < cost {
            drop(guard);
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some(&format!("Недостаточно осколков! Нужно {cost} 🧀, у вас {shards} 🧀.")),
                    true,
                )
                .await;
            return;
        }
        let mut mc = data
            .get("meme_cards")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let cat = catalog();
        let missing: Vec<&String> = cat
            .by_rarity
            .get(rarity)
            .map(|pool| {
                pool.iter()
                    .filter(|cid| mc.get(*cid).and_then(|v| v.as_i64()).unwrap_or(0) <= 0)
                    .collect()
            })
            .unwrap_or_default();
        if missing.is_empty() {
            drop(guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("Вы уже собрали все карты этой редкости!"), true)
                .await;
            return;
        }
        let new_card_id = {
            let mut rng = rand::thread_rng();
            (*missing.choose(&mut rng).unwrap()).clone()
        };
        let prev = mc.get(&new_card_id).and_then(|v| v.as_i64()).unwrap_or(0);
        mc.insert(new_card_id.clone(), json!(prev + 1));
        data["card_shards"] = json!(shards - cost);
        data["meme_cards"] = Value::Object(mc);
        state.user_mgr.set_in_cache(eff_cid, user_id, data).await;
        state.user_mgr.mark_dirty(eff_cid, user_id);
        trigger_cd(state, chat_id, user_id, "craft");
        drop(guard);
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, user_id).await;

        let card = &cat.by_id[&new_card_id];
        let num = new_card_id.strip_prefix("meme_").unwrap_or(&new_card_id);
        let r = rarity_meta(rarity);
        let _ = bot
            .answer_callback_query(&cb.id, Some(&format!("✨ Выкована карта №{num}!")), false)
            .await;
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let caption = format!(
            "🔨 <b>КАРТА ВЫКОВАНА В КУЗНИЦЕ!</b>\n{}\n👤 Мастер • {mention}\n┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n\
             🆕 «<b>{}</b>» (№{num})\n💎 Редкость • {} <b>{}</b> <code>[{}]</code>\n\
             {}\n┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n🧀 Потрачено: <b>{cost}</b> осколков",
            r.banner,
            card.name,
            r.emoji,
            r.name,
            get_rarity_stars(rarity),
            format_card_bonuses(card, 1)
        );
        let kb = build_card_caption_markup(&new_card_id, user_id, false, false, 0);
        send_card_message(state, bot, chat_id, &new_card_id, &caption, Some(&kb)).await;
        return;
    }

    if let Some(raw) = data_str.strip_prefix("card_temper_") {
        let Some((card_key, oid_str)) = raw.rsplit_once('_') else { return };
        let Ok(oid) = oid_str.parse::<i64>() else { return };
        if user_id != oid {
            let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Это не ваша карточка!"), true).await;
            return;
        }
        let cat = catalog();
        let Some(card) = cat.by_id.get(card_key) else {
            let _ = bot.answer_callback_query(&cb.id, Some("Карта не найдена."), true).await;
            return;
        };
        if let Err(left) = check_cd(state, chat_id, oid, "craft") {
            let _ = bot
                .answer_callback_query(&cb.id, Some(&format!("⏳ КД закалки: {}", fmt_seconds(left))), true)
                .await;
            return;
        }

        let eff_cid = state.user_mgr.resolve_chat_id(chat_id, oid);
        let lock = state.user_mgr.get_user_lock(eff_cid, oid);
        let guard = lock.lock().await;
        let Ok(mut data) = state.user_mgr.get_user_data_locked(eff_cid, oid, None, None).await else {
            return;
        };
        if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
            drop(guard);
            let _ = bot.answer_callback_query(&cb.id, Some("Вы забанены."), true).await;
            return;
        }
        let mut mc = data
            .get("meme_cards")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        let count = mc.get(card_key).and_then(|v| v.as_i64()).unwrap_or(0);
        if count < 2 {
            drop(guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("Нужен хотя бы 1 дубликат (2+ шт. карты) для закалки!"), true)
                .await;
            return;
        }
        let lvl = get_card_level(&data, card_key);
        if lvl >= MAX_CARD_LEVEL {
            drop(guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("Карта уже максимального уровня!"), true)
                .await;
            return;
        }
        let cost = get_temper_cost(card.rarity, lvl);
        let shards = data.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0);
        if shards < cost {
            drop(guard);
            let _ = bot
                .answer_callback_query(
                    &cb.id,
                    Some(&format!("Недостаточно осколков! Нужно {cost} 🧀, у вас {shards} 🧀.")),
                    true,
                )
                .await;
            return;
        }
        let new_lvl = lvl + 1;
        let new_count = count - 1;
        mc.insert(card_key.to_string(), json!(new_count));
        let mut levels = data
            .get("card_levels")
            .and_then(|v| v.as_object())
            .cloned()
            .unwrap_or_default();
        levels.insert(card_key.to_string(), json!(new_lvl));
        let is_fav = data.get("favorite_card_id").and_then(|v| v.as_str()) == Some(card_key);
        data["meme_cards"] = Value::Object(mc);
        data["card_shards"] = json!(shards - cost);
        data["card_levels"] = Value::Object(levels);
        state.user_mgr.set_in_cache(eff_cid, oid, data).await;
        state.user_mgr.mark_dirty(eff_cid, oid);
        trigger_cd(state, chat_id, oid, "craft");
        drop(guard);
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, oid).await;

        let can_temper_more = new_count >= 2 && new_lvl < MAX_CARD_LEVEL;
        let next_cost = if can_temper_more {
            get_temper_cost(card.rarity, new_lvl)
        } else {
            0
        };
        let r = rarity_meta(card.rarity);
        let num = card_key.strip_prefix("meme_").unwrap_or(card_key);
        let new_cap = trim_caption(&format!(
            "🔥 <b>ЗАКАЛКА УСПЕШНА! (Ур. {new_lvl}/{MAX_CARD_LEVEL})</b>\n\
             🃏 «<b>{}</b>» (№{num})\n👤 Владелец • {mention}\n┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈\n\
             💎 Редкость • {} <b>{}</b> <code>[{}]</code>\n📜 Описание • <i>{}</i>\n\n\
             {}\n🎒 В инвентаре • <b>{new_count} шт.</b>",
            card.name,
            r.emoji,
            r.name,
            get_rarity_stars(card.rarity),
            card.description,
            format_card_bonuses(card, new_lvl)
        ));
        let kb = build_card_caption_markup(card_key, oid, is_fav, can_temper_more, next_cost);
        let _ = bot
            .edit_message_caption(
                EditMessageCaptionParams::new(chat_id, msg.message_id, new_cap).markup(Some(kb)),
            )
            .await;
        let _ = bot
            .answer_callback_query(&cb.id, Some(&format!("🔥 Карта закалена до Ур. {new_lvl}!")), false)
            .await;
        return;
    }

    if let Some(raw) = data_str.strip_prefix("card_fav_") {
        let Some((card_key, oid_str)) = raw.rsplit_once('_') else { return };
        let Ok(oid) = oid_str.parse::<i64>() else { return };
        if user_id != oid {
            let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Это не ваша карточка!"), true).await;
            return;
        }
        let Ok(data) = state.user_mgr.get_user_data(chat_id, oid, None, None).await else {
            return;
        };
        let count = data
            .get("meme_cards")
            .and_then(|v| v.get(card_key))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if count <= 0 {
            let _ = bot
                .answer_callback_query(&cb.id, Some("Сначала откройте эту карту!"), true)
                .await;
            return;
        }
        let cur_fav = data.get("favorite_card_id").and_then(|v| v.as_str());
        let new_fav = if cur_fav == Some(card_key) {
            Value::Null
        } else {
            json!(card_key)
        };
        let is_set = !new_fav.is_null();
        let _ = state
            .user_mgr
            .update_user_field(chat_id, oid, "favorite_card_id", new_fav)
            .await;
        let lvl = get_card_level(&data, card_key);
        let rarity = catalog().by_id[card_key].rarity;
        let can_temper = count >= 2 && lvl < MAX_CARD_LEVEL;
        let t_cost = if can_temper { get_temper_cost(rarity, lvl) } else { 0 };
        let kb = build_card_caption_markup(card_key, oid, is_set, can_temper, t_cost);
        let _ = bot
            .edit_message_reply_markup(EditMessageReplyMarkupParams {
                chat_id,
                message_id: msg.message_id,
                reply_markup: Some(kb),
            })
            .await;
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some(if is_set { "⭐️ Карта поставлена на Витрину!" } else { "Карта убрана с Витрины." }),
                false,
            )
            .await;
        return;
    }

    if data_str.starts_with("card_sets") {
        if let Some((_, right)) = data_str.rsplit_once('_') {
            if let Ok(oid) = right.parse::<i64>() {
                if user_id != oid {
                    let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню!"), true).await;
                    return;
                }
            }
        }
        let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
            return;
        };
        let (text, kb) = build_sets_view(&data, user_id, &mention);
        safe_edit_or_replace(bot, msg, text, kb).await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if let Some(raw) = data_str.strip_prefix("card_setclaim_") {
        let Some((set_id, oid_str)) = raw.rsplit_once('_') else { return };
        let Ok(oid) = oid_str.parse::<i64>() else { return };
        if user_id != oid {
            let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Это не ваше меню!"), true).await;
            return;
        }
        let Some(s) = CARD_SETS.iter().find(|cs| cs.id == set_id) else {
            let _ = bot.answer_callback_query(&cb.id, Some("Сет не найден."), true).await;
            return;
        };
        let eff_cid = state.user_mgr.resolve_chat_id(chat_id, oid);
        let lock = state.user_mgr.get_user_lock(eff_cid, oid);
        let guard = lock.lock().await;
        let Ok(mut data) = state.user_mgr.get_user_data_locked(eff_cid, oid, None, None).await else {
            return;
        };
        let mut claimed: Vec<String> = data
            .get("claimed_card_sets")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(ToString::to_string)).collect())
            .unwrap_or_default();
        if claimed.iter().any(|x| x == set_id) {
            drop(guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("Награда за этот сет уже получена!"), true)
                .await;
            return;
        }
        let mc = data.get("meme_cards").and_then(|v| v.as_object());
        let ok_all = s.cards.iter().all(|cid| {
            mc.and_then(|m| m.get(*cid))
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                > 0
        });
        if !ok_all {
            drop(guard);
            let _ = bot
                .answer_callback_query(&cb.id, Some("Сначала соберите все карты этого сета!"), true)
                .await;
            return;
        }
        claimed.push(set_id.to_string());
        let shards = data.get("card_shards").and_then(|v| v.as_i64()).unwrap_or(0) + s.reward_shards;
        data["claimed_card_sets"] = json!(claimed);
        data["card_shards"] = json!(shards);
        let updated = data.clone();
        state.user_mgr.set_in_cache(eff_cid, oid, data).await;
        state.user_mgr.mark_dirty(eff_cid, oid);
        drop(guard);
        let _ = state.user_mgr.flush_user_cache_immediately(eff_cid, oid).await;

        let (text, kb) = build_sets_view(&updated, oid, &mention);
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, text).markup(Some(kb)))
            .await;
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some(&format!("🎁 Получено +{} 🧀 осколков за сет!", s.reward_shards)),
                true,
            )
            .await;
        return;
    }

    if let Some(raw) = data_str.strip_prefix("card_page_") {
        let parts: Vec<&str> = raw.split('_').collect();
        let (page, flt) = if parts.len() >= 3 && parts.last().and_then(|s| s.parse::<i64>().ok()).is_some() {
            let oid = parts.last().unwrap().parse::<i64>().unwrap();
            if user_id != oid {
                let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Это не ваша коллекция!"), true).await;
                return;
            }
            (parts[0].parse::<usize>().unwrap_or(0), parts[1])
        } else if parts.len() == 2 && parts[1].parse::<i64>().is_ok() {
            let oid = parts[1].parse::<i64>().unwrap();
            if user_id != oid {
                let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Это не ваша коллекция!"), true).await;
                return;
            }
            (parts[0].parse::<usize>().unwrap_or(0), "all")
        } else {
            (parts[0].parse::<usize>().unwrap_or(0), "all")
        };

        let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
            return;
        };
        let (text, kb) = render_collection_view(&data, page, flt, user_id, Some(&mention));
        safe_edit_or_replace(bot, msg, text, kb).await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_all_200_cards() {
        let cat = catalog();
        assert_eq!(cat.by_id.len(), 200);
        assert_eq!(cat.sorted_keys.len(), 200);
        assert_eq!(cat.by_id["meme_1"].name, "Золотой Дракон");
        assert_eq!(cat.by_id["meme_200"].rarity, "SECRET");
        let b = get_user_meme_bonuses(&json!({
            "meme_cards": { "meme_1": 2 }
        }));
        assert!((b.multiplier - 0.030).abs() < 1e-6);
        assert_eq!(b.flat, 600);
    }
}
