use std::sync::Arc;

use kazik_db::{user_manager::now_secs, Database, GlobalCache, UserManager};
use kazik_tg::{BotClient, Message, SendMessageParams};
use rand::seq::SliceRandom;
use rand::Rng;
use serde_json::{json, Value};

use crate::config::Config;
use crate::escape::escape_html;

#[derive(Debug, Clone, Copy)]
pub struct DiseaseInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
}

pub const DISEASES: &[DiseaseInfo] = &[
    DiseaseInfo { id: "hiv", name: "ВИЧ", desc: "Зарплата на работе падает до нуля. Сил работать нет." },
    DiseaseInfo { id: "syphilis", name: "Сифилис", desc: "Шанс успеха в преступлениях режется ровно в два раза." },
    DiseaseInfo { id: "gonorrhea", name: "Гонорея", desc: "Полный запрет на казино. Крупье брезгует пускать тебя за стол." },
    DiseaseInfo { id: "chlamydia", name: "Хламидиоз", desc: "Блокировка всех РП команд. Никаких обнимашек, поцелуев и укусов." },
    DiseaseInfo { id: "herpes", name: "Герпес", desc: "Глобальный налог на все переводы сыроежек возрастает до 30%." },
    DiseaseInfo { id: "hpv", name: "ВПЧ", desc: "Твой питомец отказывается давать бонусы и приносить доход." },
    DiseaseInfo { id: "lice", name: "Лобковые вши", desc: "За каждое твое сообщение в группе списывается 10 сыроежек на мази." },
    DiseaseInfo { id: "trichomoniasis", name: "Трихомониаз", desc: "Навык Удача в блэкджеке отключается. Перебор больше не прощается." },
    DiseaseInfo { id: "hepatitis", name: "Гепатит", desc: "Временный запрет на использование банка, кредитов и инкассации." },
    DiseaseInfo { id: "candidiasis", name: "Кандидоз", desc: "Ежедневный бонус выдает ровно половину от обычной суммы." },
    DiseaseInfo { id: "chancroid", name: "Мягкий шанкр", desc: "Комиссия на продажу крипты боту повышается до 25%." },
    DiseaseInfo { id: "mycoplasmosis", name: "Микоплазмоз", desc: "Базовая меткость в дуэлях падает до нуля." },
    DiseaseInfo { id: "ureaplasmosis", name: "Уреаплазмоз", desc: "Доступ в магазин блокируется, продавцы боятся заразиться." },
    DiseaseInfo { id: "gardnerellosis", name: "Гарднереллез", desc: "Заморозка прогресса, опыт за игры и работу больше не начисляется." },
    DiseaseInfo { id: "scabies", name: "Чесотка", desc: "Каждые 10 минут с баланса пропадает по 50 сыроежек на мази." },
    DiseaseInfo { id: "donovanosis", name: "Донованоз", desc: "Строгий запрет на заключение браков и договоров." },
    DiseaseInfo { id: "cytomegalovirus", name: "Цитомегаловирус", desc: "Твой личный налог в общак клана удваивается." },
    DiseaseInfo { id: "treponema", name: "Бледная трепонема", desc: "Кулдаун на команду кражи становится в два раза дольше." },
    DiseaseInfo { id: "tripper", name: "Триппер", desc: "Временный запрет на активацию любых промокодов." },
    DiseaseInfo { id: "balanoposthitis", name: "Баланопостит", desc: "Максимальная ставка во всех рулетках и слотах урезается до 1000 сыроежек." },
    DiseaseInfo { id: "aids", name: "СПИД", desc: "Полная блокировка всех команд экономики и игр. Твой баланс заморожен, ты в реанимации." },
    DiseaseInfo { id: "reality_flu", name: "Грипп Реальности", desc: "Ваше тело мерцает. 20% шанс, что сообщение в чате превратится в глитч." },
    DiseaseInfo { id: "autumn_blues", name: "Осенняя Хандра", desc: "Хочется спать и пить какао. Вы иногда тихо вздыхаете в чат..." },
    DiseaseInfo { id: "vhs_syndrome", name: "Аналоговый синдром", desc: "Помехи перед глазами, искажение частот и шепот из динамиков..." },
    DiseaseInfo { id: "tangerine_allergy", name: "Мандариновый передоз", desc: "Вы съели слишком много новогодних мандаринов и слегка пожелтели." },
];

pub fn find_disease(id: &str) -> Option<&'static DiseaseInfo> {
    DISEASES.iter().find(|d| d.id == id)
}

pub async fn get_top_1_hooker(
    db: &Arc<dyn Database>,
    cache: &GlobalCache,
    chat_id: i64,
) -> i64 {
    let cache_key = format!("top_1_hooker_{chat_id}");
    if let Some(v) = cache.get(&cache_key).and_then(|val| val.as_i64()) {
        return v;
    }

    let col_path = format!("chats/{chat_id}/users");
    let top_id = match db.query_top_desc(&col_path, "escort_count", 20).await {
        Ok(docs) => {
            let mut found = 0_i64;
            for (doc_id, data) in docs {
                let count = data
                    .get("escort_count")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                if count <= 0 {
                    break;
                }
                let hide = data
                    .get("hide_in_top")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let banned = data
                    .get("is_banned")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if !hide && !banned {
                    if let Ok(uid) = doc_id.parse::<i64>() {
                        found = uid;
                        break;
                    }
                }
            }
            found
        }
        Err(_) => 0,
    };

    cache.set(cache_key, json!(top_id), Some(600.0));
    top_id
}

pub async fn is_top_1_hooker(
    db: &Arc<dyn Database>,
    cache: &GlobalCache,
    chat_id: i64,
    user_id: i64,
) -> bool {
    get_top_1_hooker(db, cache, chat_id).await == user_id
}

pub async fn get_active_diseases(
    db: &Arc<dyn Database>,
    cache: &GlobalCache,
    user_mgr: &UserManager,
    chat_id: i64,
    user_id: i64,
    u_data: Option<&Value>,
) -> Vec<String> {
    let owned_data;
    let data = match u_data {
        Some(d) => d,
        None => match user_mgr.get_user_data(chat_id, user_id, None, None).await {
            Ok(d) => {
                owned_data = d;
                &owned_data
            }
            Err(_) => return Vec::new(),
        },
    };

    let Some(diseases_obj) = data.get("diseases").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    if diseases_obj.is_empty() {
        return Vec::new();
    }

    if is_top_1_hooker(db, cache, chat_id, user_id).await {
        return Vec::new();
    }

    let now = now_secs();
    let mut active = Vec::new();
    let mut to_delete = Vec::new();

    for (d, exp_val) in diseases_obj {
        let exp = exp_val.as_f64().unwrap_or(0.0);
        if now < exp {
            active.push(d.clone());
        } else {
            to_delete.push(d.clone());
        }
    }

    if !to_delete.is_empty() {
        let mut updated = diseases_obj.clone();
        for d in to_delete {
            updated.remove(&d);
        }
        let _ = user_mgr
            .update_user_field(chat_id, user_id, "diseases", Value::Object(updated))
            .await;
    }

    active
}

pub async fn infect_user(
    cfg: &Config,
    user_mgr: &UserManager,
    chat_id: i64,
    user_id: i64,
) -> Vec<&'static str> {
    if user_id == cfg.creator_id {
        return Vec::new();
    }
    let Ok(data) = user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return Vec::new();
    };
    let mut current = data
        .get("diseases")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();

    let names = {
        let mut rng = rand::thread_rng();
        let count = rng.gen_range(1..=DISEASES.len());
        let chosen: Vec<&DiseaseInfo> = DISEASES.choose_multiple(&mut rng, count).collect();
        let exp = now_secs() + 3600.0;
        let mut names = Vec::with_capacity(chosen.len());
        for d in chosen {
            current.insert(d.id.to_string(), json!(exp));
            names.push(d.name);
        }
        names
    };
    let _ = user_mgr
        .update_user_field(chat_id, user_id, "diseases", Value::Object(current))
        .await;
    names
}

pub async fn cmd_std(
    cfg: &Config,
    db: &Arc<dyn Database>,
    cache: &GlobalCache,
    user_mgr: &UserManager,
    bot: &BotClient,
    message: &Message,
) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());

    let is_immune = is_top_1_hooker(db, cache, chat_id, user_id).await;
    let Ok(data) = user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), user.username.as_deref())
        .await
    else {
        return;
    };

    let mut diseases = data
        .get("diseases")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let now = now_secs();
    let mut active = Vec::new();
    let mut expired = Vec::new();
    for (k, v) in &diseases {
        let exp = v.as_f64().unwrap_or(0.0);
        if now < exp {
            active.push((k.clone(), exp));
        } else {
            expired.push(k.clone());
        }
    }
    if !expired.is_empty() {
        for k in expired {
            diseases.remove(&k);
        }
        let _ = user_mgr
            .update_user_field(chat_id, user_id, "diseases", Value::Object(diseases))
            .await;
    }

    if user_id == cfg.creator_id {
        let _ = bot
            .send_message(SendMessageParams::new(
                chat_id,
                "🛡 <b>Режим Бога:</b> Ваш организм настолько стойкий, что вы физически не можете заразиться ЗППП. Полный иммунитет.",
            ))
            .await;
        return;
    }

    if active.is_empty() && !is_immune {
        let _ = bot
            .send_message(SendMessageParams::new(
                chat_id,
                "✅ <b>Вы абсолютно здоровы!</b> Никаких ЗППП не обнаружено.",
            ))
            .await;
        return;
    }

    let mut text = format!("🩺 <b>Медицинская карта: {full_name}</b>\n\n");
    if is_immune {
        text.push_str(
            "👑 <b>Топ-1 Путана:</b> Ваш организм настолько привык к этой жизни, что выработал абсолютный иммунитет ко всем заболеваниям. Вы хронически больны всем, но симптомы вас больше не беспокоят.\n\n",
        );
        for d in DISEASES {
            text.push_str(&format!("🦠 <b>{}</b> (Хроническое)\n", d.name));
        }
    } else {
        for (id, exp) in active {
            if let Some(d_info) = find_disease(&id) {
                let rem_min = ((exp - now) / 60.0).floor() as i64;
                text.push_str(&format!(
                    "🦠 <b>{}</b> (Осталось: {} мин.)\n<i>{}</i>\n\n",
                    d_info.name, rem_min, d_info.desc
                ));
            }
        }
    }

    let _ = bot.send_message(SendMessageParams::new(chat_id, text)).await;
}

pub async fn cmd_heal(
    db: &Arc<dyn Database>,
    cache: &GlobalCache,
    user_mgr: &UserManager,
    bot: &BotClient,
    message: &Message,
) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());

    let Ok(data) = user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    let medkit_count = data
        .get("inventory")
        .and_then(|v| v.get("medkit"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    if medkit_count <= 0 {
        let _ = bot
            .send_message(SendMessageParams::new(
                chat_id,
                "❌ У вас нет Аптечки! Купите её в магазине <code>/shop</code>.",
            ))
            .await;
        return;
    }

    let active = get_active_diseases(db, cache, user_mgr, chat_id, user_id, Some(&data)).await;
    if active.is_empty() {
        let _ = bot
            .send_message(SendMessageParams::new(
                chat_id,
                "✅ Вы абсолютно здоровы, использовать Аптечку не требуется!",
            ))
            .await;
        return;
    }

    match user_mgr
        .remove_item_from_inventory(chat_id, user_id, "medkit", 1)
        .await
    {
        Ok(true) => {
            let _ = user_mgr
                .update_user_field(chat_id, user_id, "diseases", json!({}))
                .await;
            let _ = bot
                .send_message(SendMessageParams::new(
                    chat_id,
                    format!(
                        "💊 <b>{full_name}</b> использовал Аптечку и полностью вылечился от всех заболеваний!"
                    ),
                ))
                .await;
        }
        _ => {
            let _ = bot
                .send_message(SendMessageParams::new(
                    chat_id,
                    "Ошибка при использовании аптечки.",
                ))
                .await;
        }
    }
}

pub async fn infect_full_house(
    cfg: &Config,
    user_mgr: &UserManager,
    chat_id: i64,
    user_id: i64,
) -> Vec<&'static str> {
    if cfg.creator_ids.contains(&user_id) || user_id == cfg.creator_id {
        return Vec::new();
    }
    let Ok(data) = user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return Vec::new();
    };
    let mut current = data
        .get("diseases")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let exp = now_secs() + 900.0;
    let mut names = Vec::new();
    for d in &DISEASES[..21] {
        current.insert(d.id.to_string(), json!(exp));
        names.push(d.name);
    }
    let _ = user_mgr
        .update_user_field(chat_id, user_id, "diseases", Value::Object(current))
        .await;
    names
}

pub async fn remove_disease(
    user_mgr: &UserManager,
    chat_id: i64,
    user_id: i64,
    disease_id: &str,
) -> bool {
    let Ok(data) = user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return false;
    };
    let Some(mut diseases) = data
        .get("diseases")
        .and_then(|v| v.as_object())
        .cloned()
    else {
        return false;
    };
    let Some(exp_val) = diseases.get(disease_id).and_then(|v| v.as_f64()) else {
        return false;
    };
    let was_active = now_secs() < exp_val;
    diseases.remove(disease_id);
    let _ = user_mgr
        .update_user_field(chat_id, user_id, "diseases", Value::Object(diseases))
        .await;
    was_active
}
