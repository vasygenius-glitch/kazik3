use std::collections::BTreeSet;

use kazik_tg::{BotClient, Message, SendMessageParams};

use crate::escape::escape_html;
use crate::state::AppState;

pub const CHANGELOG_TEXT: &str = "🆕 <b>ПОСЛЕДНИЕ ОБНОВЛЕНИЯ КАЗИКА (2.1 — ЧЕСТНЫЕ ДРОПЫ И КАРТЫ):</b>\n\n\
• 🃏 <b>Коллекция свинок (200 карт):</b> Кейсы (<code>/cases</code>), коллекция (<code>/cards</code>), осколки, кузница, закалка карт и тематические сеты!\n\
• 🛡️ <b>Честная экономика и Антибуст:</b> 24-часовой карантин крупных переводов перед Престижем и прогрессивный налог.\n\
• ⚔️ <b>Тактические Дуэли и Бункер:</b> Пошаговые дуэли и полноценная карточная игра <code>/bunker</code> прямо в ЛС + чате!\n\
• 📈 <b>Криптобиржа и Акции:</b> Реалтайм-графики, листинги монет и сезонные акции компаний.\n\
• 💬 <b>Боевой пропуск & Суд:</b> Ежедневные квесты (<code>/bp</code>, <code>/quests</code>) и система исков (<code>/sue</code>).\n\n\
💡 <i>Есть идеи или нашли баг? Напишите нам:</i> <code>/suggest ваш текст</code> или <code>/bug описание</code>!";

pub async fn cmd_feedback(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    is_bug: bool,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let feedback_text = raw_args.trim();
    if feedback_text.is_empty() {
        let prompt = if is_bug {
            "🐞 <b>Сообщить о баге</b>\n\n\
             Если нашли баг — напишите команду и описание проблемы:\n\
             <code>/bug [описание бага]</code>\n\n\
             <i>(если шуточные репорты, то вы получите варн)</i>"
        } else {
            "💡 <b>Обратная связь разработчику</b>\n\n\
             Напишите вашу идею, предложение или сообщение о баге сразу после команды:\n\
             <code>/suggest Хочу чтобы добавили...</code>\n\
             <code>/bug Нашел ошибку в...</code>\n\n\
             <i>Сообщение будет мгновенно доставлено Создателю бота!</i>"
        };
        let _ = bot
            .send_message(
                SendMessageParams::new(chat_id, prompt).reply_to(message.message_id),
            )
            .await;
        return;
    }

    let destinations: BTreeSet<i64> = state
        .config
        .creator_ids
        .iter()
        .copied()
        .filter(|&id| id != 0)
        .collect();
    if destinations.is_empty() {
        let _ = bot
            .send_html(chat_id, "❌ Система обратной связи временно отключена.")
            .await;
        return;
    }

    let tag = if is_bug { "🐞 <b>БАГ-РЕПОРТ</b>" } else { "💡 <b>ПРЕДЛОЖЕНИЕ / ОТЗЫВ</b>" };
    let chat_type_str = if message.chat.is_private() {
        "ЛС".to_string()
    } else {
        format!("Группа: {}", escape_html(message.chat.title.as_deref().unwrap_or("Без названия")))
    };
    let uname = user
        .username
        .as_deref()
        .map(|s| format!("@{s}"))
        .unwrap_or_else(|| "нет юзернейма".to_string());

    let report = format!(
        "{tag}\n\n\
         👤 <b>От:</b> {} ({uname}, ID: <code>{}</code>)\n\
         📍 <b>Откуда:</b> {chat_type_str} (<code>{chat_id}</code>)\n\
         ━━━━━━━━━━━━━━━━━━━━\n\
         📝 <b>Текст:</b>\n{}",
        escape_html(&user.full_name()),
        user.id,
        escape_html(feedback_text),
    );

    let mut sent_ok = false;
    for cid in destinations {
        if bot.send_html(cid, report.clone()).await.is_ok() {
            sent_ok = true;
        }
    }
    if sent_ok {
        let reply_txt = if is_bug {
            "✅ <b>Баг-репорт отправлен!</b> Спасибо за помощь.\n<i>(если шуточные репорты, то вы получите варн)</i>"
        } else {
            "✅ <b>Ваше сообщение успешно отправлено Создателю!</b> Спасибо за ваш вклад в развитие бота ❤️"
        };
        let _ = bot
            .send_message(
                SendMessageParams::new(chat_id, reply_txt).reply_to(message.message_id),
            )
            .await;
    } else {
        let _ = bot
            .send_message(
                SendMessageParams::new(
                    chat_id,
                    "❌ Не удалось отправить сообщение. Попробуйте позже.",
                )
                .reply_to(message.message_id),
            )
            .await;
    }
}

pub async fn cmd_changelog(bot: &BotClient, message: &Message) {
    let _ = bot
        .send_message(
            SendMessageParams::new(message.chat.id, CHANGELOG_TEXT).reply_to(message.message_id),
        )
        .await;
}
