use std::sync::Arc;
use std::time::Duration;

use kazik_db::{Database, GlobalCache};
use kazik_tg::BotClient;

pub const ALLOWED_TEXT_COMMANDS: &[&str] = &[
    "кусь", "обнять", "поцеловать", "ударить", "погладить", "укусить",
    "поделиться водой", "вместе бежать", "напугать",
    "диктор", "мут", "бан", "варн",
    "снять варн", "снять", "повысить", "понизить", "админы", "кто админ", "создать банк",
    "выплатить", "вернуть", "кредит", "мои долги", "рейтинг", "калькулятор",
    "выданные кредиты", "помощь по кредитам",
    "приветствие", "заметка", "антилинк", "антивойс",
    "био", "+правила", "правила", "+", "спасибо", "спс", "rep", "реп", "уважение",
    "стата", "топ",
    "казино", "блэкджек", "рулетка", "слоты", "кости", "крапс", "банка", "шлюха", "договор",
    "профиль", "банк стат", "банкстат", "банк гайд", "гайд банкира", "гайд банк", "банк",
    "оплатить аренду", "продлить аренду", "аренда оплатить", "аренда продлить",
    "инвентарь", "inv", "inventory", "stocks", "season", "сезон",
    "престиж", "перерождение", "ранг престижа", "клан",
    "сделка", "наследство", "ограбить банк", "украсть", "нанять", "заказать", "эскорт",
    "проститут", "топ путан", "топ эскорт", "аудит", "лобби бан", "лобби разбан",
    "брак", "подарок", "развод", "вызвать на дуэль", "дуэль", "бан крипты", "разбан крипты",
    "джекпот", "пот", "банк игра", "куш",
    "назначить судью", "снять судью", "подать иск", "суд", "приговор", "осудить",
    "бесплатный кейс", "бонусный кейс", "бесплатный кейс свинок", "бк свинок", "бк",
    "free_case", "freecase", "bonus_case", "bonuscase", "daily_case",
    "бесплатный_кейс", "бесплатныйкейс", "бонусный_кейс", "бонусныйкейс",
];

pub fn is_valid_command(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    if lower.starts_with('/') || lower.starts_with('!') || lower.starts_with('?') {
        return true;
    }
    ALLOWED_TEXT_COMMANDS
        .iter()
        .any(|cmd| lower.starts_with(cmd))
}

pub fn format_time_left(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;

    fn get_word<'a>(num: i64, forms: [&'a str; 3]) -> &'a str {
        let m100 = num % 100;
        if (11..=14).contains(&m100) {
            return forms[2];
        }
        match num % 10 {
            1 => forms[0],
            2..=4 => forms[1],
            _ => forms[2],
        }
    }

    let mut res = Vec::new();
    if hours > 0 {
        res.push(format!("{hours} {}", get_word(hours, ["час", "часа", "часов"])));
    }
    if minutes > 0 {
        res.push(format!(
            "{minutes} {}",
            get_word(minutes, ["минуту", "минуты", "минут"])
        ));
    }
    if secs > 0 || res.is_empty() {
        res.push(format!(
            "{secs} {}",
            get_word(secs, ["секунду", "секунды", "секунд"])
        ));
    }
    res.join(" ")
}

/// Formats an integer with spaces every 3 digits (`1_000_000` -> `1 000 000`).
pub fn format_spaces(n: i64) -> String {
    let neg = n < 0;
    let s = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3 + 1);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(' ');
        }
        out.push(ch);
    }
    if neg {
        out.push('-');
    }
    out.chars().rev().collect()
}

pub async fn check_maintenance(db: &Arc<dyn Database>, cache: &GlobalCache) -> bool {
    if let Some(cached) = cache.get("maintenance_mode") {
        return cached.as_bool().unwrap_or(false);
    }
    let status = match db.get_doc("bot_settings/maintenance").await {
        Ok(Some(doc)) => doc.get("active").and_then(|v| v.as_bool()).unwrap_or(false),
        _ => false,
    };
    cache.set("maintenance_mode", serde_json::Value::Bool(status), Some(60.0));
    status
}

pub fn schedule_delete(bot: Arc<BotClient>, chat_id: i64, message_ids: Vec<i64>, delay_secs: u64) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(delay_secs)).await;
        for mid in message_ids {
            let _ = bot.delete_message(chat_id, mid).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{format_spaces, format_time_left};

    #[test]
    fn russian_plural_time_formatting() {
        assert_eq!(format_time_left(3661), "1 час 1 минуту 1 секунду");
        assert_eq!(format_time_left(7322), "2 часа 2 минуты 2 секунды");
        assert_eq!(format_time_left(18735), "5 часов 12 минут 15 секунд");
        assert_eq!(format_time_left(0), "0 секунд");
    }

    #[test]
    fn spaces_formatting() {
        assert_eq!(format_spaces(1_500_000), "1 500 000");
        assert_eq!(format_spaces(-5000), "-5 000");
    }
}
