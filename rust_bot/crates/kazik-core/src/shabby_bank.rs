use std::path::Path;
use std::sync::Arc;

use bytes::Bytes;
use kazik_db::user_manager::now_secs;
use kazik_db::{Database, UserManager};
use kazik_tg::{InlineKeyboardBuilder, InlineKeyboardMarkup};
use rand::Rng;
use serde_json::{json, Map, Value};

use crate::escape::escape_html;
use crate::utils::format_spaces;

pub const SHABBY_BANKER_IDS: &[i64] = &[6896326008, 7081184095];

pub const WADIYA_RELOCATION_FEE_RATE: f64 = 0.40;

pub const COST_EXTINGUISH: i64 = 45_000;
pub const COST_PATCH_ROOF: i64 = 55_000;
pub const COST_POISON_RATS: i64 = 35_000;
pub const COST_CALM_BABKI: i64 = 30_000;
pub const COST_BRIBE_INSPECTOR: i64 = 90_000;
pub const COST_CUSTOMS_DEAL: i64 = 80_000;
pub const COST_LUX_CLEANING: i64 = 40_000;
pub const COST_FEAST: i64 = 50_000;
pub const COST_FOREX_BET: i64 = 40_000;
pub const COST_PAY_RENT: i64 = 75_000;

pub const DAILY_RENT_SECONDS: i64 = 86_400;
pub const EARLY_RENT_PAY_SECONDS: i64 = 86_400;
pub const SMUGGLE_COOLDOWN: i64 = 1200;
pub const FOREX_COOLDOWN: i64 = 1500;
pub const ALADEEN_COOLDOWN: i64 = 900;
pub const INCIDENT_COOLDOWN: i64 = 900;

pub const WADIYA_TICKERS: &[&str] = &[
    "1 сыр. = 911.00 ВДР 📈 (Слова «рост» и «обвал» переименованы в «Аладин»)",
    "1 баррель = 420 сыр. 🛢 (Сырные вышки качают чёрное золото прямо из-под башни)",
    "1 сыр. = 777.00 ВДР 🚀 (Шпиль высотки признан 100% острым по ГОСТу Аладина)",
    "1 сыр. = 140.00 ВДР 🐪 (На Олимпиаде Вадии победил Аладин со стартовым пистолетом)",
    "1 сыр. = 500.00 ВДР ☢️ (Мирный сырный уран обогащён для VIP-тостеров Вадии)",
    "1 сыр. = 333.00 ВДР 👑 (Понедельники официально отменены указом Адмирала-Генерала)",
];

pub fn get_wadiya_ticker(now: i64) -> &'static str {
    let idx = ((now.max(0) / 1800) as usize) % WADIYA_TICKERS.len();
    WADIYA_TICKERS[idx]
}

pub fn load_shabby_bank_image(assets_root: &str) -> Option<Bytes> {
    let p = Path::new(assets_root).join("shabby_bank.jpg");
    std::fs::read(p).ok().map(Bytes::from)
}

pub fn is_shabby_bank(bank_data: Option<&Value>, banker_id: Option<i64>) -> bool {
    if let Some(bid) = banker_id {
        if SHABBY_BANKER_IDS.contains(&bid) {
            return true;
        }
    }
    let Some(data) = bank_data.and_then(|v| v.as_object()) else {
        return false;
    };
    if let Some(b_id) = data.get("banker_id").and_then(|v| v.as_i64()) {
        if SHABBY_BANKER_IDS.contains(&b_id) {
            return true;
        }
    }
    if let Some(co) = data.get("co_bankers").and_then(|v| v.as_array()) {
        for item in co {
            let cid = item
                .as_i64()
                .or_else(|| item.as_str().and_then(|s| s.parse::<i64>().ok()));
            if let Some(id) = cid {
                if SHABBY_BANKER_IDS.contains(&id) {
                    return true;
                }
            }
        }
    }
    data.get("is_shabby")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || data
            .get("shabby_hardcore")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        || data
            .get("wadiya_relocated")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
}

pub fn get_default_shabby_fields() -> Map<String, Value> {
    let now = now_secs() as i64;
    let mut m = Map::new();
    m.insert("is_shabby".into(), json!(true));
    m.insert("shabby_hardcore".into(), json!(true));
    m.insert("wadiya_relocated".into(), json!(true));
    m.insert("durability".into(), json!(100));
    m.insert("fire_risk".into(), json!(15));
    m.insert("rats_infestation".into(), json!(10));
    m.insert("babki_queue".into(), json!(20));
    m.insert("inspection_anger".into(), json!(15));
    m.insert("border_heat".into(), json!(15));
    m.insert("power_grid".into(), json!(true));
    m.insert("rent_paid_until".into(), json!(now + DAILY_RENT_SECONDS));
    m.insert("last_incident_time".into(), json!(now));
    m.insert("last_smuggle_time".into(), json!(0));
    m.insert("last_forex_time".into(), json!(0));
    m.insert("last_aladeen_time".into(), json!(0));
    m.insert("smuggle_runs".into(), json!(0));
    m.insert("oil_barrels".into(), json!(1000));
    m.insert("total_disasters_survived".into(), json!(0));
    m
}

pub fn render_bar(value: i64, max_value: i64, length: usize) -> String {
    let max_v = max_value.max(1);
    let val = value.clamp(0, max_v);
    let filled = ((val as f64 / max_v as f64) * (length as f64)).round() as usize;
    let filled = filled.min(length);
    format!("{}{}", "▓".repeat(filled), "░".repeat(length - filled))
}

pub fn format_wadiya_relocation_announcement(bank_data: &Value, relocation_fee: i64) -> String {
    let bank_name = escape_html(
        bank_data
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Доисторический"),
    );
    let owner = escape_html(
        bank_data
            .get("banker_name")
            .and_then(|v| v.as_str())
            .unwrap_or("Банкир"),
    );
    let co_names: Vec<String> = bank_data
        .get("co_banker_names")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(escape_html))
                .collect()
        })
        .unwrap_or_default();
    let owners = if co_names.is_empty() {
        owner
    } else {
        format!("{owner} & {}", co_names.join(", "))
    };
    let new_capital = bank_data
        .get("capital")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    format!(
        "🚨🛢 <b>ЭКСТРЕННЫЙ ВЫПУСК НОВОСТЕЙ ВАДИИ!</b> 🛢🚨\n\n\
         🏛 Банк <b>«{bank_name}»</b> (👑 {owners}) накопил столько сыроежек, что в подвале прорвало чёрное золото — \
         они официально стали <b>НЕФТЯНЫМИ МАГНАТАМИ!</b>\n\n\
         🐪 Прощай, пыльный КПП Табулистан! Собрав чемоданы пармезана, боссы выкупили за <b>40% капитала</b> \
         (<code>-{}</code> сыр.) землю прямо у дворца Адмирала-Генерала Аладина и отстроили в Вадии \
         новую золотую высотку <b>«ВАДИЯ VIP-БАНК • ALADEEN OIL TOWER»</b> с максимально острым шпилем!\n\n\
         💼 Остаток в казне после стройки: <b>{}</b> сыр.\n\
         🛢 Стартовый резерв: <b>1,000</b> барр. нефти | 📈 Вклады работают в VIP-режиме\n\n\
         <i>«Пусть завистники в Табулистане кусают табуле. Этот переезд официально признан... АЛАДИН!»</i> ☢️😀",
        format_spaces(relocation_fee),
        format_spaces(new_capital),
    )
}

pub fn check_and_apply_shabby_decay(bank_data: &Value) -> (Map<String, Value>, Option<String>) {
    let now = now_secs() as i64;
    let mut updates = Map::new();
    let mut capital = bank_data
        .get("capital")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    let relocated = bank_data
        .get("wadiya_relocated")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !relocated {
        let relocation_fee = (capital as f64 * WADIYA_RELOCATION_FEE_RATE) as i64;
        capital = (capital - relocation_fee).max(0);
        let oil_barrels = bank_data
            .get("oil_barrels")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            + 1000;
        let rent_until = bank_data
            .get("rent_paid_until")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .max(now + DAILY_RENT_SECONDS);

        updates.insert("is_shabby".into(), json!(true));
        updates.insert("shabby_hardcore".into(), json!(true));
        updates.insert("wadiya_relocated".into(), json!(true));
        updates.insert("wadiya_relocation_paid".into(), json!(relocation_fee));
        updates.insert("wadiya_relocated_at".into(), json!(now));
        updates.insert("capital".into(), json!(capital));
        updates.insert("durability".into(), json!(100));
        updates.insert("fire_risk".into(), json!(10));
        updates.insert("rats_infestation".into(), json!(5));
        updates.insert("babki_queue".into(), json!(15));
        updates.insert("inspection_anger".into(), json!(10));
        updates.insert("border_heat".into(), json!(10));
        updates.insert("power_grid".into(), json!(true));
        updates.insert("rent_paid_until".into(), json!(rent_until));
        updates.insert("last_incident_time".into(), json!(now));
        updates.insert("oil_barrels".into(), json!(oil_barrels));

        let relocation_text = format!(
            "🛢✈️ <b>ПЕРЕЕЗД В РЕСПУБЛИКУ ВАДИЯ!</b>\n\
             Из-за колоссальных залежей сыроежек вы стали <b>нефтяными магнатами</b>!\n\
             💸 За <b>40% от капитала банка</b> (<code>-{}</code> сыр.) вы выкупили золотой участок у дворца Аладина и построили небоскрёб <b>Aladeen Oil Tower</b>! (+1,000 🛢)",
            format_spaces(relocation_fee)
        );
        return (updates, Some(relocation_text));
    }

    let last_check = bank_data
        .get("last_incident_time")
        .and_then(|v| v.as_i64())
        .unwrap_or(now);
    let elapsed = now - last_check;
    if elapsed < INCIDENT_COOLDOWN {
        return (updates, None);
    }

    updates.insert("last_incident_time".into(), json!(now));
    let mut durability = bank_data.get("durability").and_then(|v| v.as_i64()).unwrap_or(100);
    let mut fire_risk = bank_data.get("fire_risk").and_then(|v| v.as_i64()).unwrap_or(15);
    let mut rats = bank_data
        .get("rats_infestation")
        .and_then(|v| v.as_i64())
        .unwrap_or(10);
    let mut babki = bank_data.get("babki_queue").and_then(|v| v.as_i64()).unwrap_or(20);
    let mut anger = bank_data
        .get("inspection_anger")
        .and_then(|v| v.as_i64())
        .unwrap_or(15);
    let mut border_heat = bank_data.get("border_heat").and_then(|v| v.as_i64()).unwrap_or(15);
    let mut oil_barrels = bank_data.get("oil_barrels").and_then(|v| v.as_i64()).unwrap_or(1000);
    let mut survived = bank_data
        .get("total_disasters_survived")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);

    let mut rng = rand::thread_rng();
    oil_barrels += rng.gen_range(80..=220);
    durability = (durability - rng.gen_range(2..=5)).max(0);
    fire_risk = (fire_risk + rng.gen_range(3..=7)).min(100);
    rats = (rats + rng.gen_range(2..=6)).min(100);
    babki = (babki + rng.gen_range(4..=9)).min(100);
    anger = (anger + rng.gen_range(2..=6)).min(100);
    border_heat = (border_heat + rng.gen_range(2..=5)).min(100);

    let rent_until = bank_data
        .get("rent_paid_until")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let mut rent_warning = String::new();
    if now > rent_until {
        let rent_penalty = 75_000;
        capital = (capital - rent_penalty).max(0);
        durability = (durability - 5).max(0);
        rent_warning = format!(
            "\n⚠️ <b>МИНИСТЕРСТВО НЕФТИ ВАДИИ:</b> Просрочена концессия участка под башней! \
             Гвардия Аладина опечатала шлагбаум и списала <b>{}</b> сыр. штрафа!",
            format_spaces(rent_penalty)
        );
    }

    let roll: f64 = rng.gen();
    let mut incident_text: Option<String> = None;

    if border_heat >= 70 && roll < 0.22 {
        let confiscated = capital.min(rng.gen_range(80_000..=200_000));
        capital = (capital - confiscated).max(0);
        border_heat = 25;
        survived += 1;
        incident_text = Some(format!(
            "🕵️ <b>НАЛЁТ ИНСПЕКТОРОВ ООН НА НЕФТЕХРАНИЛИЩЕ!</b>\n\
             Комиссия с дозиметрами вломилась на 88-й этаж проверять, зачем вашим сыроежкам центрифуги с острым верхом!\n\
             💸 Откупились золотыми часами: <b>{}</b> сыр.!",
            format_spaces(confiscated)
        ));
    } else if fire_risk >= 65 && roll < 0.40 {
        let burned = capital.min(rng.gen_range(60_000..=160_000));
        capital = (capital - burned).max(0);
        durability = (durability - rng.gen_range(4..=9)).max(0);
        fire_risk = (fire_risk + 10).min(100);
        anger = (anger + 10).min(100);
        survived += 1;
        incident_text = Some(format!(
            "🔥 <b>ПЕРЕГРЕВ «МИРНОЙ СЫРНОЙ ЦЕНТРИФУГИ»!</b>\n\
             На техническом этаже закипела нефть вперемешку с пармезаном — закоптило мраморный атриум!\n\
             💸 Ущерб оборудованию: <b>{}</b> сыр. | 🏢 Фасад: <b>{durability}%</b>",
            format_spaces(burned)
        ));
    } else if rats >= 60 && roll < 0.56 {
        let stolen = capital.min(rng.gen_range(35_000..=95_000));
        capital = (capital - stolen).max(0);
        survived += 1;
        incident_text = Some(format!(
            "🐪 <b>ВЕРБЛЮДЫ И КОЗЫ ПРОРВАЛИСЬ В ЗОЛОТОЙ ЛИФТ!</b>\n\
             Караван призовых верблюдов Аладина зашёл с парадного входа и сжевал пачку облигаций на ресепшене!\n\
             💸 Убыток: <b>{}</b> сыр.!",
            format_spaces(stolen)
        ));
    } else if anger >= 75 && roll < 0.70 {
        let fine = capital.min(rng.gen_range(90_000..=200_000));
        capital = (capital - fine).max(0);
        anger = 30;
        survived += 1;
        incident_text = Some(format!(
            "🎖 <b>ВНЕЗАПНЫЙ ВИЗИТ АДМИРАЛА-ГЕНЕРАЛА АЛАДИНА!</b>\n\
             Аладин вышел из золотого Гелика и прищурился: «Шпиль вашей высотки недостаточно острый! Круглый верх — для лузеров!»\n\
             💸 Скинулись на срочную заточку шпиля: <b>{}</b> сыр.!",
            format_spaces(fine)
        ));
    } else if durability <= 20 && roll < 0.78 {
        let repair_hit = capital.min(rng.gen_range(50_000..=120_000));
        capital = (capital - repair_hit).max(0);
        durability = (durability - 8).max(0);
        incident_text = Some(format!(
            "🛢 <b>НЕФТЯНОЙ ФОНТАН В ДЖАКУЗИ ПЕНТХАУСА!</b>\n\
             Из позолоченного крана вместо шампанского хлынула сырая нефть и залила VIP-стойку!\n\
             💸 Залиты купюросчётные машинки, ремонт: <b>{}</b> сыр.!",
            format_spaces(repair_hit)
        ));
    } else if roll < 0.84 {
        let bonus_oil = rng.gen_range(300..=700);
        let gift = rng.gen_range(150_000..=420_000);
        oil_barrels += bonus_oil;
        capital += gift;
        incident_text = Some(format!(
            "🛢 <b>ЗОЛОТОЙ ГЕЙЗЕР НА КАЧАЛКЕ №1!</b>\n\
             Ваши нефтяные вышки у входа в Aladeen Oil Tower пробили сверхглубокий пласт «Экстра-Сыр-Брент»!\n\
             💰 Доход: <b>+{}</b> сыр. | 🛢 Добыча: <b>+{bonus_oil}</b> барр.!",
            format_spaces(gift)
        ));
    } else if roll < 0.90 {
        let gift = rng.gen_range(120_000..=320_000);
        capital += gift;
        border_heat = (border_heat + 5).min(100);
        incident_text = Some(format!(
            "🏎 <b>ЧАЕВЫЕ ОТ НЕФТЯНОГО ШЕЙХА НА ЗОЛОТОМ ГЕЛИКЕ!</b>\n\
             Магнат припарковался у мраморного подиума, заценил золотые лифты и оставил кейс сыроежек на чай!\n\
             💰 В кассу: <b>+{}</b> сыр.!",
            format_spaces(gift)
        ));
    } else if roll < 0.95 {
        let hype_cash = rng.gen_range(90_000..=240_000);
        capital += hype_cash;
        babki = (babki + 8).min(100);
        incident_text = Some(format!(
            "🏅 <b>ВАДИЙСКИЕ ОЛИМПИЙСКИЕ ИГРЫ У ВАШЕЙ ВЫСОТКИ!</b>\n\
             Аладин лично пробежал 100-метровку у входа (подстрелив конкурентов) — туристы ринулись открывать вклады!\n\
             💰 Комиссия новых клиентов: <b>+{}</b> сыр.",
            format_spaces(hype_cash)
        ));
    } else if rng.gen::<f64>() < 0.30 {
        updates.insert("power_grid".into(), json!(false));
        incident_text = Some(
            "⚡ <b>БЛЭКАУТ НА 88-М ЭТАЖЕ!</b>\n\
             Гигантская золотая вывеска «ВАДИЯ VIP-БАНК» вырубила подстанцию! Лифты зависли, пора дёрнуть рубильник!"
                .to_string(),
        );
    }

    if !rent_warning.is_empty() {
        incident_text = Some(match incident_text {
            Some(prev) => format!("{prev}\n{rent_warning}"),
            None => rent_warning,
        });
    }

    updates.insert("durability".into(), json!(durability));
    updates.insert("fire_risk".into(), json!(fire_risk));
    updates.insert("rats_infestation".into(), json!(rats));
    updates.insert("babki_queue".into(), json!(babki));
    updates.insert("inspection_anger".into(), json!(anger));
    updates.insert("border_heat".into(), json!(border_heat));
    updates.insert("capital".into(), json!(capital));
    updates.insert("oil_barrels".into(), json!(oil_barrels));
    updates.insert("total_disasters_survived".into(), json!(survived));

    (updates, incident_text)
}

pub async fn collect_depositor_maintenance(
    db: &Arc<dyn Database>,
    user_mgr: &UserManager,
    chat_id: i64,
    banker_id: i64,
    max_total_fee: i64,
) -> i64 {
    let col_path = format!("chats/{chat_id}/users");
    let Ok(docs) = db.list_collection(&col_path).await else {
        return 0;
    };
    let mut total_collected = 0_i64;
    for (doc_id, data) in docs {
        if total_collected >= max_total_fee {
            break;
        }
        let matches_bank = data
            .get("bank_name")
            .and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
            })
            == Some(banker_id);
        if !matches_bank {
            continue;
        }
        let dep = data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
        if dep < 1_000 {
            continue;
        }
        let Ok(uid) = doc_id.parse::<i64>() else {
            continue;
        };
        let lock = user_mgr.get_user_lock(chat_id, uid);
        let _u_guard = lock.lock().await;
        let Ok(mut u_data) = user_mgr.get_user_data_locked(chat_id, uid, None, None).await else {
            continue;
        };
        let cur_dep = u_data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
        if cur_dep < 1_000 {
            continue;
        }
        let fee = (((cur_dep as f64) * 0.002) as i64).clamp(1, 3000);
        let new_dep = (cur_dep - fee).max(0);
        u_data["bank_deposit"] = json!(new_dep);
        user_mgr.set_in_cache(chat_id, uid, u_data).await;
        user_mgr.mark_dirty(chat_id, uid);
        drop(_u_guard);
        let _ = user_mgr.flush_user_cache_immediately(chat_id, uid).await;
        total_collected += fee;
    }
    total_collected
}

pub fn format_shabby_bank_stats(
    bank_data: &Value,
    total_depositors: i64,
    total_deposits: i64,
    total_loans_given: i64,
    audit_warning: &str,
    incident_text: Option<&str>,
) -> String {
    let capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    let rate = bank_data
        .get("deposit_rate")
        .and_then(|v| v.as_f64())
        .unwrap_or(13.0);
    let name = bank_data
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Вадия VIP-банк");

    let durability = bank_data.get("durability").and_then(|v| v.as_i64()).unwrap_or(100);
    let fire_risk = bank_data.get("fire_risk").and_then(|v| v.as_i64()).unwrap_or(15);
    let rats = bank_data
        .get("rats_infestation")
        .and_then(|v| v.as_i64())
        .unwrap_or(10);
    let babki = bank_data.get("babki_queue").and_then(|v| v.as_i64()).unwrap_or(20);
    let anger = bank_data
        .get("inspection_anger")
        .and_then(|v| v.as_i64())
        .unwrap_or(15);
    let border_heat = bank_data.get("border_heat").and_then(|v| v.as_i64()).unwrap_or(15);
    let power = bank_data
        .get("power_grid")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let survived = bank_data
        .get("total_disasters_survived")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let smuggle_runs = bank_data
        .get("smuggle_runs")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let oil_barrels = bank_data
        .get("oil_barrels")
        .and_then(|v| v.as_i64())
        .unwrap_or(1000);

    let now = now_secs() as i64;
    let ticker = get_wadiya_ticker(now);

    let rent_until = bank_data
        .get("rent_paid_until")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let rent_status = if now >= rent_until {
        "🔴 ПРОСРОЧЕНО (Гвардия у шлагбаума!)".to_string()
    } else {
        let diff = rent_until - now;
        let hrs = diff / 3600;
        let mins = (diff % 3600) / 60;
        if diff <= 10800 {
            let td = if hrs > 0 {
                format!("{hrs}ч {mins}м")
            } else {
                format!("{mins}м")
            };
            format!("🟡 Скоро истечет! ({td})")
        } else {
            format!("🟢 Оплачено ({hrs} ч.)")
        }
    };

    let power_status = if power {
        "🟢 380V GOLD TOWER"
    } else {
        "🔴 БЛЭКАУТ (Лифты стоят!)"
    };

    let mut warnings: Vec<String> = Vec::new();
    if durability <= 15 {
        warnings.push("🚨 <b>АВАРИЯ:</b> Шпиль затупился! Аладин в бешенстве!".into());
    }
    if fire_risk >= 75 {
        warnings.push("🔥 <b>ПЕРЕГРЕВ:</b> Центрифуги в пентхаусе дымят!".into());
    }
    if babki >= 85 {
        warnings.push("👸 <b>ПРОБКА ИЗ ШЕЙХОВ:</b> Гелики перекрыли подиум!".into());
    }
    if anger >= 80 {
        warnings.push("🎖 <b>АЛАДИН РЯДОМ:</b> Личный кортеж подъезжает ко входу!".into());
    }
    if border_heat >= 80 {
        warnings.push("🕵️ <b>САНКЦИИ ООН:</b> Инспекторы проверяют сырные баррели!".into());
    }
    if !power {
        warnings.push("⚡ <b>НЕТ СВЕТА:</b> Золотая вывеска потухла!".into());
    }
    if now < rent_until && (rent_until - now) <= 3600 {
        let mins_left = ((rent_until - now) / 60).max(1);
        warnings.push(format!(
            "📜 <b>КОНЦЕССИЯ ВАДИИ:</b> Осталось {mins_left} мин.! Продлите аренду участка заранее."
        ));
    }

    let status_block = if warnings.len() > 3 {
        format!(
            "{}\n⚠️ <i>...и ещё {} угроз!</i>\n",
            warnings[..3].join("\n"),
            warnings.len() - 3
        )
    } else if !warnings.is_empty() {
        format!("{}\n", warnings.join("\n"))
    } else {
        String::new()
    };

    let inc_block = match incident_text {
        Some(t) if !t.is_empty() => format!("\n💥 <b>СВОДКА:</b>\n{t}\n"),
        _ => String::new(),
    };

    let banker_name = escape_html(
        bank_data
            .get("banker_name")
            .and_then(|v| v.as_str())
            .unwrap_or("🦖"),
    );
    let co_names: Vec<String> = bank_data
        .get("co_banker_names")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(escape_html)).collect())
        .unwrap_or_default();
    let owners_line = if co_names.is_empty() {
        format!("👑 <b>Нефтяной магнат:</b> {banker_name}\n")
    } else {
        format!(
            "👑 <b>Нефтяные магнаты:</b> {banker_name} & 🤝 <b>{}</b>\n",
            co_names.join(", ")
        )
    };
    let slogan_line = "<i>«Всё максимально Аладин: сыроежки качают нефть прямо из пустыни Вадии»</i>\n";

    let mut text = format!(
        "🏛 <b>{}</b> <i>[Вадия • Aladeen Oil Tower]</i>\n\
         {owners_line}{slogan_line}\
         📡 <code>{ticker}</code>\n\n\
         💰 <b>Капитал банка:</b> {} сыр.\n\
         📈 <b>Ставка:</b> <b>{rate}%</b> в день | 🛢 <b>Нефти:</b> <b>{}</b> барр.\n\n\
         🏙 <b>СОСТОЯНИЕ ВЫСОТКИ В ВАДИИ:</b>\n\
         🏢 Золотой фасад: [{}] <b>{durability}%</b>\n\
         🔥 Нефте-центрифуга: [{}] <b>{fire_risk}%</b>\n\
         🐪 Верблюды в лобби: [{}] <b>{rats}%</b>\n\
         👸 Очередь шейхов: [{}] <b>{babki}%</b>\n\
         🎖 Капризы Аладина: [{}] <b>{anger}%</b>\n\
         🕵️ Санкции ООН: [{}] <b>{border_heat}%</b>\n\
         ⚡ Энергия: {power_status}\n\
         📜 Концессия: {rent_status}\n\
         🚢 Танкеров: <b>{smuggle_runs}</b> | 🏆 ЧП: <b>{survived}</b>\n\n\
         👥 <b>Вкладчиков:</b> {total_depositors} | 🏦 <b>Вклады:</b> {} сыр.\n\
         🤝 <b>Кредитов:</b> {} сыр.\n\
         {inc_block}{status_block}{audit_warning}",
        escape_html(name),
        format_spaces(capital),
        format_spaces(oil_barrels),
        render_bar(durability, 100, 5),
        render_bar(fire_risk, 100, 5),
        render_bar(rats, 100, 5),
        render_bar(babki, 100, 5),
        render_bar(anger, 100, 5),
        render_bar(border_heat, 100, 5),
        format_spaces(total_deposits),
        format_spaces(total_loans_given),
    );

    if text.chars().count() > 1020 {
        text = text.replace(slogan_line, "");
    }
    text
}

pub fn get_shabby_bank_kb(banker_id: i64, bank_data: &Value) -> InlineKeyboardMarkup {
    let mut b = InlineKeyboardBuilder::new();
    let power = bank_data.get("power_grid").and_then(|v| v.as_bool()).unwrap_or(true);
    let babki = bank_data.get("babki_queue").and_then(|v| v.as_i64()).unwrap_or(20);
    let fire = bank_data.get("fire_risk").and_then(|v| v.as_i64()).unwrap_or(15);
    let durability = bank_data.get("durability").and_then(|v| v.as_i64()).unwrap_or(100);
    let rats = bank_data.get("rats_infestation").and_then(|v| v.as_i64()).unwrap_or(10);
    let anger = bank_data.get("inspection_anger").and_then(|v| v.as_i64()).unwrap_or(15);
    let border_heat = bank_data.get("border_heat").and_then(|v| v.as_i64()).unwrap_or(15);

    if !power {
        b = b.button("⚡ Врубить генератор", format!("bshabby_power_{banker_id}"));
    }
    if fire >= 50 {
        b = b.button(
            format!("🧯 Охладить качалки ({}k)", COST_EXTINGUISH / 1000),
            format!("bshabby_extinguish_{banker_id}"),
        );
    }
    if babki >= 55 {
        b = b.button(
            format!("🥂 Коктейли шейхам ({}k)", COST_CALM_BABKI / 1000),
            format!("bshabby_calm_{banker_id}"),
        );
    }
    if durability <= 65 {
        b = b.button(
            format!("🏢 Подточить шпиль ({}k)", COST_PATCH_ROOF / 1000),
            format!("bshabby_patch_{banker_id}"),
        );
    }
    if rats >= 45 {
        b = b.button(
            format!("🐪 Выгнать верблюдов ({}k)", COST_POISON_RATS / 1000),
            format!("bshabby_poison_{banker_id}"),
        );
    }
    if anger >= 45 {
        b = b.button(
            format!("🎖 Гелик Аладину ({}k)", COST_BRIBE_INSPECTOR / 1000),
            format!("bshabby_bribe_{banker_id}"),
        );
    }
    if border_heat >= 45 {
        b = b.button(
            format!("🕵️ Занести ООН ({}k)", COST_CUSTOMS_DEAL / 1000),
            format!("bshabby_customs_{banker_id}"),
        );
    }

    let now = now_secs() as i64;
    let rent_until = bank_data.get("rent_paid_until").and_then(|v| v.as_i64()).unwrap_or(0);
    if now >= rent_until {
        b = b.button(
            format!("📜 Оплатить участок ({}k)", COST_PAY_RENT / 1000),
            format!("bshabby_rent_{banker_id}"),
        );
    } else if (rent_until - now) <= EARLY_RENT_PAY_SECONDS {
        b = b.button(
            format!("📜 Продлить участок ({}k)", COST_PAY_RENT / 1000),
            format!("bshabby_rent_{banker_id}"),
        );
    }

    b = b
        .button("🛢 Качнуть нефть (ОПЭК)", format!("bshabby_smuggle_{banker_id}"))
        .button("☢️ Вердикт «Аладин?»", format!("bshabby_aladeen_{banker_id}"))
        .button(
            format!("💱 Нефтебиржа ВДР ({}k)", COST_FOREX_BET / 1000),
            format!("bshabby_forex_{banker_id}"),
        )
        .button(
            format!("🐪 Саммит ОПЭК ({}k)", COST_FEAST / 1000),
            format!("bshabby_feast_{banker_id}"),
        )
        .button(
            format!("✨ Полировка шпиля ({}k)", COST_LUX_CLEANING / 1000),
            format!("bshabby_clean_{banker_id}"),
        )
        .button("🔄 Обновить", format!("bstat_main_{banker_id}"))
        .button("📖 Гайд магната", format!("bshabby_guide_{banker_id}"))
        .button("👥 Вкладчики", format!("bstat_deps_{banker_id}"))
        .button("🤝 Должники", format!("bstat_loans_{banker_id}"))
        .button("⚙️ Настройки", format!("bstat_settings_{banker_id}"))
        .button("⬆️ Улучшения", format!("bstat_upgrades_{banker_id}"))
        .button("💼 Схемы", format!("bstat_schemes_{banker_id}"))
        .adjust(2);
    b.as_markup()
}

pub fn get_shabby_guide_text() -> &'static str {
    "📖 <b>ГАЙД НЕФТЯНОГО МАГНАТА: «РЕСПУБЛИКА ВАДИЯ • ALADEEN OIL TOWER»</b>\n\n\
     🛢 <b>Великий переезд:</b>\n\
     Из-за запредельного количества сыроежек ваш банк стал нефтегигантом! За <b>40% от капитала</b> вы покинули \
     КПП Табулистан, выкупили землю у дворца Адмирала-Генерала Аладина и построили элитную золотую высотку с острым шпилем.\n\n\
     🛢 <b>Качнуть нефть (ОПЭК):</b>\n\
     Раз в 20 минут отправляет танкер с сырной нефтью мимо инспекторов ООН. \
     Приносит <b>+250k–850k сыр.</b> и сотни баррелей нефти в статистику.\n\n\
     ☢️ <b>Вердикт «Аладин или Аладин?»:</b>\n\
     Раз в 15 минут Аладин выносит вердикт вашему банку: может накинуть грант из нефтяного фонда, оценить остроту шпиля \
     и разогнать очередь или потребовать золотой бюст в лобби.\n\n\
     💱 <b>Нефтебиржа ВДР:</b>\n\
     Торги вадийским риалом и нефтяными фьючерсами (раз в 25 минут).\n\n\
     🐪 <b>Саммит ОПЭК и ✨ Полировка шпиля:</b>\n\
     Угощаете делегации на вертолётной площадке 88-го этажа — снимаете санкции ООН, капризы Аладина и выгоняете верблюдов из золотого лифта.\n\n\
     👥 <b>VIP-сервисный сбор:</b> При обслуживании башни с вкладчиков удерживается до 0.2% (не более 3,000 сыр.)!"
}

pub fn get_shabby_guide_kb(banker_id: i64) -> InlineKeyboardMarkup {
    InlineKeyboardBuilder::new()
        .button("⬅️ Назад в высотку", format!("bstat_main_{banker_id}"))
        .adjust(1)
        .as_markup()
}

pub async fn execute_shabby_repair(
    db: &Arc<dyn Database>,
    user_mgr: &UserManager,
    chat_id: i64,
    banker_id: i64,
    action: &str,
    bank_data: &Value,
) -> (bool, String, Map<String, Value>) {
    let capital = bank_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
    let now = now_secs() as i64;
    let mut updates = Map::new();

    match action {
        "extinguish" => {
            if capital < COST_EXTINGUISH {
                return (false, format!("❌ Нужно {} сыр. в капитале на охлаждение нефтекачек и центрифуги!", format_spaces(COST_EXTINGUISH)), updates);
            }
            let dep_fee = collect_depositor_maintenance(db, user_mgr, chat_id, banker_id, 25_000).await;
            let cost_after = (COST_EXTINGUISH - dep_fee).max(0);
            let new_capital = (capital - cost_after).max(0);
            let drop = { rand::thread_rng().gen_range(35..=55) };
            let fire = (bank_data.get("fire_risk").and_then(|v| v.as_i64()).unwrap_or(15) - drop).max(5);
            let dep_note = if dep_fee > 0 { format!("\n👥 <i>Сервисный сбор с вкладчиков: +{} сыр.</i>", format_spaces(dep_fee)) } else { String::new() };
            updates.insert("capital".into(), json!(new_capital));
            updates.insert("fire_risk".into(), json!(fire));
            (true, format!("🧯 <b>Нефтекачки и сырная центрифуга охлаждены!</b>\nЗалили жидкий азот в реактор пентхауса. Нагрузка упала до <b>{fire}%</b>!{dep_note}"), updates)
        }
        "patch" => {
            if capital < COST_PATCH_ROOF {
                return (false, format!("❌ Нужно {} сыр. в капитале на золотые плиты и заточку шпиля!", format_spaces(COST_PATCH_ROOF)), updates);
            }
            let dep_fee = collect_depositor_maintenance(db, user_mgr, chat_id, banker_id, 25_000).await;
            let cost_after = (COST_PATCH_ROOF - dep_fee).max(0);
            let new_capital = (capital - cost_after).max(0);
            let add = { rand::thread_rng().gen_range(25..=40) };
            let durability = (bank_data.get("durability").and_then(|v| v.as_i64()).unwrap_or(100) + add).min(100);
            let dep_note = if dep_fee > 0 { format!("\n👥 <i>Сервисный сбор с вкладчиков: +{} сыр.</i>", format_spaces(dep_fee)) } else { String::new() };
            updates.insert("capital".into(), json!(new_capital));
            updates.insert("durability".into(), json!(durability));
            (true, format!("🏢 <b>Шпиль заточен, золото блестит!</b>\nАладин одобрил остроту крыши. Состояние высотки: <b>{durability}%</b>!{dep_note}"), updates)
        }
        "poison" => {
            if capital < COST_POISON_RATS {
                return (false, format!("❌ Нужно {} сыр. в капитале на охрану против верблюдов!", format_spaces(COST_POISON_RATS)), updates);
            }
            let dep_fee = collect_depositor_maintenance(db, user_mgr, chat_id, banker_id, 25_000).await;
            let cost_after = (COST_POISON_RATS - dep_fee).max(0);
            let new_capital = (capital - cost_after).max(0);
            let drop = { rand::thread_rng().gen_range(35..=60) };
            let rats = (bank_data.get("rats_infestation").and_then(|v| v.as_i64()).unwrap_or(10) - drop).max(5);
            let dep_note = if dep_fee > 0 { format!("\n👥 <i>Сервисный сбор с вкладчиков: +{} сыр.</i>", format_spaces(dep_fee)) } else { String::new() };
            updates.insert("capital".into(), json!(new_capital));
            updates.insert("rats_infestation".into(), json!(rats));
            (true, format!("🐪 <b>Верблюды и козы выдворены из золотого лифта!</b>\nОхрана в костюмах оттеснила караван к пальмам. Чистота лобби: верблюдов <b>{rats}%</b>!{dep_note}"), updates)
        }
        "calm" => {
            if capital < COST_CALM_BABKI {
                return (false, format!("❌ Нужно {} сыр. в капитале на золотой раф и прохладные коктейли шейхам!", format_spaces(COST_CALM_BABKI)), updates);
            }
            let dep_fee = collect_depositor_maintenance(db, user_mgr, chat_id, banker_id, 25_000).await;
            let cost_after = (COST_CALM_BABKI - dep_fee).max(0);
            let new_capital = (capital - cost_after).max(0);
            let drop = { rand::thread_rng().gen_range(35..=55) };
            let babki = (bank_data.get("babki_queue").and_then(|v| v.as_i64()).unwrap_or(20) - drop).max(5);
            let dep_note = if dep_fee > 0 { format!("\n👥 <i>Сервисный сбор с вкладчиков: +{} сыр.</i>", format_spaces(dep_fee)) } else { String::new() };
            updates.insert("capital".into(), json!(new_capital));
            updates.insert("babki_queue".into(), json!(babki));
            (true, format!("🥂 <b>Шейхи и VIP-гости развлечены коктейлями!</b>\nЗолотые Гелики разъехались по парковке. Очередь: <b>{babki}%</b>!{dep_note}"), updates)
        }
        "bribe" => {
            if capital < COST_BRIBE_INSPECTOR {
                return (false, format!("❌ Нужно {} сыр. в капитале на золотой Гелик для Аладина!", format_spaces(COST_BRIBE_INSPECTOR)), updates);
            }
            let dep_fee = collect_depositor_maintenance(db, user_mgr, chat_id, banker_id, 25_000).await;
            let cost_after = (COST_BRIBE_INSPECTOR - dep_fee).max(0);
            let new_capital = (capital - cost_after).max(0);
            let dep_note = if dep_fee > 0 { format!("\n👥 <i>Сервисный сбор с вкладчиков: +{} сыр.</i>", format_spaces(dep_fee)) } else { String::new() };
            updates.insert("capital".into(), json!(new_capital));
            updates.insert("inspection_anger".into(), json!(0));
            (true, format!("🎖 <b>Адмирал-Генерал Аладин в восторге!</b>\n«Очень Аладин! Отныне эта башня — восьмое чудо Вадии!» Капризы Аладина сброшены в 0!{dep_note}"), updates)
        }
        "customs" => {
            if capital < COST_CUSTOMS_DEAL {
                return (false, format!("❌ Нужно {} сыр. в капитале на «дипломатический пакет» для комиссии ООН!", format_spaces(COST_CUSTOMS_DEAL)), updates);
            }
            let dep_fee = collect_depositor_maintenance(db, user_mgr, chat_id, banker_id, 25_000).await;
            let cost_after = (COST_CUSTOMS_DEAL - dep_fee).max(0);
            let new_capital = (capital - cost_after).max(0);
            let drop = { rand::thread_rng().gen_range(45..=70) };
            let heat = (bank_data.get("border_heat").and_then(|v| v.as_i64()).unwrap_or(15) - drop).max(0);
            let dep_note = if dep_fee > 0 { format!("\n👥 <i>Сервисный сбор с вкладчиков: +{} сыр.</i>", format_spaces(dep_fee)) } else { String::new() };
            updates.insert("capital".into(), json!(new_capital));
            updates.insert("border_heat".into(), json!(heat));
            (true, format!("🕵️ <b>Инспекторы ООН уехали с сувенирами!</b>\nВ отчёте написали, что острая башня — это «высотный молокозавод». Санкции снижены до <b>{heat}%</b>!{dep_note}"), updates)
        }
        "feast" => {
            if capital < COST_FEAST {
                return (false, format!("❌ Нужно {} сыр. в капитале на саммит ОПЭК на вертолётной площадке!", format_spaces(COST_FEAST)), updates);
            }
            let dep_fee = collect_depositor_maintenance(db, user_mgr, chat_id, banker_id, 25_000).await;
            let cost_after = (COST_FEAST - dep_fee).max(0);
            let (d1, d2, tip) = {
                let mut rng = rand::thread_rng();
                let tip = if rng.gen::<f64>() < 0.40 { rng.gen_range(80_000..=220_000) } else { 0 };
                (rng.gen_range(25..=40), rng.gen_range(25..=40), tip)
            };
            let new_capital = (capital - cost_after).max(0) + tip;
            let heat = (bank_data.get("border_heat").and_then(|v| v.as_i64()).unwrap_or(15) - d1).max(0);
            let anger = (bank_data.get("inspection_anger").and_then(|v| v.as_i64()).unwrap_or(15) - d2).max(0);
            let dep_note = if dep_fee > 0 { format!("\n👥 <i>Сервисный сбор с вкладчиков: +{} сыр.</i>", format_spaces(dep_fee)) } else { String::new() };
            let tip_note = if tip > 0 { format!("\n🎁 <i>Министр нефти Вадии заценил пармезан и оставил +{} сыр. чаевых!</i>", format_spaces(tip)) } else { String::new() };
            updates.insert("capital".into(), json!(new_capital));
            updates.insert("border_heat".into(), json!(heat));
            updates.insert("inspection_anger".into(), json!(anger));
            (true, format!("🐪 <b>САММИТ ОПЭК НА 88-М ЭТАЖЕ ПРОШЁЛ ШИКАРНО!</b>\nНа вертолётной площадке жарили шашлык с выдержанным чеддером под салют Аладина.\n🕵️ Санкции ООН: <b>{heat}%</b> | 🎖 Капризы Аладина: <b>{anger}%</b>{tip_note}{dep_note}"), updates)
        }
        "forex" => {
            let last_forex = bank_data.get("last_forex_time").and_then(|v| v.as_i64()).unwrap_or(0);
            if now - last_forex < FOREX_COOLDOWN {
                let mins_left = ((FOREX_COOLDOWN - (now - last_forex) + 59) / 60).max(1);
                return (false, format!("⏳ На бирже Вадии объявлен «Час Аладина»! Торги откроются через <b>{mins_left} мин.</b>"), updates);
            }
            if capital < COST_FOREX_BET {
                return (false, format!("❌ Нужно {} сыр. в капитале для входа на нефтебиржу Вадии!", format_spaces(COST_FOREX_BET)), updates);
            }
            let (outcome, profit, barrels_gain, loss) = {
                let mut rng = rand::thread_rng();
                (
                    rng.gen::<f64>(),
                    rng.gen_range(150_000..=480_000),
                    rng.gen_range(150..=400),
                    rng.gen_range(40_000..=110_000),
                )
            };
            updates.insert("last_forex_time".into(), json!(now));
            if outcome < 0.50 {
                let barrels = bank_data.get("oil_barrels").and_then(|v| v.as_i64()).unwrap_or(1000);
                updates.insert("capital".into(), json!(capital + profit));
                updates.insert("oil_barrels".into(), json!(barrels + barrels_gain));
                (true, format!("📈 <b>НЕФТЬ ВАДИИ УЛЕТЕЛА В КОСМОС!</b>\nАладин заявил в ООН, что качает только «экологичную сырную нефть» — котировки ВДР взорвались!\n💰 Чистая прибыль: <b>+{}</b> сыр. (+{barrels_gain} 🛢)", format_spaces(profit)), updates)
            } else if outcome < 0.78 {
                let real_loss = capital.min(loss);
                let babki = (bank_data.get("babki_queue").and_then(|v| v.as_i64()).unwrap_or(20) - 20).max(0);
                updates.insert("capital".into(), json!((capital - real_loss).max(0)));
                updates.insert("babki_queue".into(), json!(babki));
                (true, format!("📉 <b>КОРРЕКЦИЯ НА СЛОВАХ ПРО КРУГЛЫЕ ШПИЛИ!</b>\nВы потеряли <b>-{}</b> сыр. на фьючерсах, но шейхи в ужасе выбежали из очереди проверять свои вышки!\n👸 Очередь у входа снижена до <b>{babki}%</b>.", format_spaces(real_loss)), updates)
            } else {
                let anger = (bank_data.get("inspection_anger").and_then(|v| v.as_i64()).unwrap_or(15) - 20).max(0);
                let heat = (bank_data.get("border_heat").and_then(|v| v.as_i64()).unwrap_or(15) - 15).max(0);
                updates.insert("inspection_anger".into(), json!(anger));
                updates.insert("border_heat".into(), json!(heat));
                (true, format!("🏅 <b>НАЦБАНК ВАДИИ ВЫДАЛ ДИВИДЕНДЫ БИЛЕТАМИ НА ОЛИМПИАДУ!</b>\nДепозит вернулся в ноль, но вы раздали золотые приглашения на «Игры Аладина» всем инспекторам!\n🎖 Капризы Аладина: <b>{anger}%</b> | 🕵️ Санкции ООН: <b>{heat}%</b>"), updates)
            }
        }
        "clean" => {
            if capital < COST_LUX_CLEANING {
                return (false, format!("❌ Нужно {} сыр. в капитале на полировку золотого шпиля!", format_spaces(COST_LUX_CLEANING)), updates);
            }
            let dep_fee = collect_depositor_maintenance(db, user_mgr, chat_id, banker_id, 25_000).await;
            let cost_after = (COST_LUX_CLEANING - dep_fee).max(0);
            let new_capital = (capital - cost_after).max(0);
            let durability = (bank_data.get("durability").and_then(|v| v.as_i64()).unwrap_or(100) + 15).min(100);
            let rats = (bank_data.get("rats_infestation").and_then(|v| v.as_i64()).unwrap_or(10) - 20).max(0);
            let heat = (bank_data.get("border_heat").and_then(|v| v.as_i64()).unwrap_or(15) - 15).max(0);
            let dep_note = if dep_fee > 0 { format!("\n👥 <i>Сервисный сбор с вкладчиков: +{} сыр.</i>", format_spaces(dep_fee)) } else { String::new() };
            updates.insert("capital".into(), json!(new_capital));
            updates.insert("durability".into(), json!(durability));
            updates.insert("rats_infestation".into(), json!(rats));
            updates.insert("border_heat".into(), json!(heat));
            (true, format!("✨ <b>Высотка сияет на всю пустыню Вадии!</b>\nЗолотой шпиль отполирован до зеркального блеска, мрамор блестит, верблюды ушли.\n🏢 Фасад: <b>{durability}%</b> | 🐪 Верблюды: <b>{rats}%</b> | 🕵️ Санкции: <b>{heat}%</b>{dep_note}"), updates)
        }
        "smuggle" => {
            let last_smuggle = bank_data.get("last_smuggle_time").and_then(|v| v.as_i64()).unwrap_or(0);
            if now - last_smuggle < SMUGGLE_COOLDOWN {
                let mins_left = ((SMUGGLE_COOLDOWN - (now - last_smuggle) + 59) / 60).max(1);
                return (false, format!("⏳ Танкеры ещё загружаются в порту Вадии! Следующая отгрузка через <b>{mins_left} мин.</b>"), updates);
            }
            if capital < 50_000 {
                return (false, "❌ Нужно минимум 50 000 сыр. в капитале на фрахт нефтяного танкера!".into(), updates);
            }
            let heat = bank_data.get("border_heat").and_then(|v| v.as_i64()).unwrap_or(15);
            let runs = bank_data.get("smuggle_runs").and_then(|v| v.as_i64()).unwrap_or(0);
            let barrels = bank_data.get("oil_barrels").and_then(|v| v.as_i64()).unwrap_or(1000);
            let fail_chance = (0.15 + (heat as f64 / 160.0)).min(0.75);
            let (roll, profit, barrels_added, heat_add, fine) = {
                let mut rng = rand::thread_rng();
                (
                    rng.gen::<f64>(),
                    rng.gen_range(250_000..=850_000),
                    rng.gen_range(250..=650),
                    rng.gen_range(10..=20),
                    rng.gen_range(80_000..=160_000),
                )
            };
            updates.insert("last_smuggle_time".into(), json!(now));
            if roll >= fail_chance {
                let new_heat = (heat + heat_add).min(100);
                updates.insert("capital".into(), json!(capital + profit));
                updates.insert("border_heat".into(), json!(new_heat));
                updates.insert("smuggle_runs".into(), json!(runs + 1));
                updates.insert("oil_barrels".into(), json!(barrels + barrels_added));
                (true, format!("🛢 <b>ТАНКЕР НЕФТИ ОПЭК ПРОШЁЛ МИМО САНКЦИЙ!</b>\nВы сбыли {barrels_added} баррелей сырной нефти под видом «оливкового масла Вадии»!\n💰 Чистая прибыль: <b>+{}</b> сыр. | 🛢 Всего нефти: <b>{}</b> барр.\n🕵️ Санкции ООН выросли до <b>{new_heat}%</b>.", format_spaces(profit), format_spaces(barrels + barrels_added)), updates)
            } else {
                let real_fine = capital.min(fine);
                let new_heat = (heat + 18).min(100);
                let new_anger = (bank_data.get("inspection_anger").and_then(|v| v.as_i64()).unwrap_or(15) + 15).min(100);
                updates.insert("capital".into(), json!((capital - real_fine).max(0)));
                updates.insert("border_heat".into(), json!(new_heat));
                updates.insert("inspection_anger".into(), json!(new_anger));
                (true, format!("🚨 <b>ТАНКЕР ДОСМОТРЕЛ ПАТРУЛЬ ООН!</b>\nВ бочках с «гуманитарным сыром» нашли сырую нефть и инструкцию к центрифуге!\n💸 Потери капитала: <b>-{}</b> сыр. | 🕵️ Санкции: <b>{new_heat}%</b>", format_spaces(real_fine)), updates)
            }
        }
        "aladeen" => {
            let last_aladeen = bank_data.get("last_aladeen_time").and_then(|v| v.as_i64()).unwrap_or(0);
            if now - last_aladeen < ALADEEN_COOLDOWN {
                let mins_left = ((ALADEEN_COOLDOWN - (now - last_aladeen) + 59) / 60).max(1);
                return (false, format!("⏳ Адмирал-Генерал в душе с золотой уткой! Следующий вердикт через <b>{mins_left} мин.</b>"), updates);
            }
            let (roll, grant, barrels_bonus, bonus, fine) = {
                let mut rng = rand::thread_rng();
                (
                    rng.gen::<f64>(),
                    rng.gen_range(350_000..=950_000),
                    rng.gen_range(200..=500),
                    rng.gen_range(200_000..=500_000),
                    rng.gen_range(100_000..=260_000),
                )
            };
            updates.insert("last_aladeen_time".into(), json!(now));
            if roll < 0.48 {
                let barrels = bank_data.get("oil_barrels").and_then(|v| v.as_i64()).unwrap_or(1000);
                updates.insert("capital".into(), json!(capital + grant));
                updates.insert("oil_barrels".into(), json!(barrels + barrels_bonus));
                updates.insert("inspection_anger".into(), json!(0));
                (true, format!("☢️ <b>ВЕРДИКТ АЛАДИНА: «ВАШ БАНК — АЛАДИН!»</b> 😀\n<i>(Это... позитивный Аладин!)</i>\nГенерал подарил грант из Нефтяного Фонда Вадии: <b>+{}</b> сыр. (+{barrels_bonus} 🛢) и обнулил капризы!", format_spaces(grant)), updates)
            } else if roll < 0.78 {
                let babki = (bank_data.get("babki_queue").and_then(|v| v.as_i64()).unwrap_or(20) - 30).max(0);
                updates.insert("capital".into(), json!(capital + bonus));
                updates.insert("babki_queue".into(), json!(babki));
                updates.insert("durability".into(), json!(100));
                (true, format!("🚀 <b>ВЕРДИКТ ПО ШПИЛЮ: «МАКСИМАЛЬНО ОСТРЫЙ!»</b>\nУчёные подтвердили: форма высотки на 100% пугает врагов Вадии! Шейхи в восторге занесли <b>+{}</b> сыр.!", format_spaces(bonus)), updates)
            } else {
                let real_fine = capital.min(fine);
                let heat = (bank_data.get("border_heat").and_then(|v| v.as_i64()).unwrap_or(15) - 20).max(0);
                updates.insert("capital".into(), json!((capital - real_fine).max(0)));
                updates.insert("border_heat".into(), json!(heat));
                (true, format!("☢️ <b>ВЕРДИКТ АЛАДИНА: «ВАШ БАНК — АЛАДИН!»</b> 😟\n<i>(Это... негативный Аладин...)</i>\nАладин обиделся на малое число своих портретов в лифте (-<b>{}</b> сыр. на золотой бюст), но разогнал комиссию ООН (-20% санкций)!", format_spaces(real_fine)), updates)
            }
        }
        "rent" => {
            if capital < COST_PAY_RENT {
                return (false, format!("❌ Нужно {} сыр. в капитале на оплату нефтяной концессии участка в Вадии!", format_spaces(COST_PAY_RENT)), updates);
            }
            let rent_until_curr = bank_data.get("rent_paid_until").and_then(|v| v.as_i64()).unwrap_or(0);
            if now < rent_until_curr && (rent_until_curr - now) > EARLY_RENT_PAY_SECONDS {
                let hrs_left = (rent_until_curr - now) / 3600;
                return (false, format!("⏳ Участок ещё оплачен (осталось {hrs_left} ч.). Продление доступно за {} ч. до конца!", EARLY_RENT_PAY_SECONDS / 3600), updates);
            }
            let new_capital = capital - COST_PAY_RENT;
            let rent_until = now.max(rent_until_curr) + DAILY_RENT_SECONDS;
            let hrs_total = ((rent_until - now) / 3600).max(0);
            updates.insert("capital".into(), json!(new_capital));
            updates.insert("rent_paid_until".into(), json!(rent_until));
            (true, format!("📜 <b>Нефтяная концессия в Вадии продлена на 24 часа!</b>\nУчасток под высоткой оплачен ещё на {hrs_total} ч., гвардия салютует."), updates)
        }
        "power" => {
            let ok = { rand::thread_rng().gen::<f64>() < 0.85 };
            if ok {
                updates.insert("power_grid".into(), json!(true));
                (true, "⚡ <b>ЩЕЛК!</b>\nЗолотой рубильник включён! Вывеска «ВАДИЯ VIP-БАНК» снова слепит всю пустыню!".into(), updates)
            } else {
                let shock = capital.min(20_000);
                updates.insert("capital".into(), json!((capital - shock).max(0)));
                updates.insert("power_grid".into(), json!(false));
                (true, format!("⚡ <b>ШАРАХНУЛО ТОКОМ!</b>\nСгорел золотой стабилизатор (-{} сыр.), свет не зажёгся. Жмите ещё раз!", format_spaces(shock)), updates)
            }
        }
        _ => (false, "Неизвестное действие.".into(), updates),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shabby_bank_detection_and_relocation() {
        assert!(is_shabby_bank(None, Some(6896326008)));
        assert!(!is_shabby_bank(None, Some(12345)));
        let bank = json!({ "banker_id": 6896326008_i64, "capital": 1_000_000 });
        let (updates, msg) = check_and_apply_shabby_decay(&bank);
        assert_eq!(updates["capital"].as_i64(), Some(600_000));
        assert_eq!(updates["wadiya_relocation_paid"].as_i64(), Some(400_000));
        assert!(msg.unwrap().contains("ВАДИЯ"));
        assert_eq!(render_bar(60, 100, 5), "▓▓▓░░");
    }
}
