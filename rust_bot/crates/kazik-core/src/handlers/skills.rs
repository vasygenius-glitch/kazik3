use kazik_tg::{BotClient, Message};
use serde_json::{json, Value};

use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::state::AppState;

pub struct SkillSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub base_price: i64,
}

pub const SKILLS: &[SkillSpec] = &[
    SkillSpec {
        id: "luck",
        name: "🍀 Удача",
        desc: "Увеличивает шансы в казино",
        base_price: 50_000,
    },
    SkillSpec {
        id: "stealth",
        name: "🥷 Скрытность",
        desc: "Увеличивает шанс успеха в /crime и команде украсть",
        base_price: 100_000,
    },
    SkillSpec {
        id: "negotiation",
        name: "💼 Бизнесмен",
        desc: "Снижает налоги при сборе бонуса",
        base_price: 200_000,
    },
];

pub async fn cmd_skills(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
    let _guard = lock.lock().await;

    let Ok(mut data) = state
        .user_mgr
        .get_user_data_locked(eff_cid, user_id, Some(&full_name), user.username.as_deref())
        .await
    else {
        return;
    };

    let sick =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data))
            .await;
    if sick.iter().any(|d| d == "gardnerellosis") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Гарднереллез</b>: Ваш прогресс заморожен, вы не можете улучшать навыки и получать опыт!",
            )
            .await;
        return;
    }

    let mut skills = data
        .get("skills")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();

    let Some(sk_id) = raw_args.split_whitespace().next() else {
        let mut text = String::from("🎯 <b>Ваши навыки:</b>\n\n");
        for sk in SKILLS {
            let level = skills.get(sk.id).and_then(|v| v.as_i64()).unwrap_or(0);
            let price = sk.base_price * (level + 1);
            text.push_str(&format!(
                "{} (Уровень {level}/5)\n<i>{}</i>\n",
                sk.name, sk.desc
            ));
            if level < 5 {
                text.push_str(&format!(
                    "Улучшить: <code>/skills {}</code> за {price} сыроежек\n\n",
                    sk.id
                ));
            } else {
                text.push_str("<i>Максимальный уровень!</i>\n\n");
            }
        }
        let _ = bot.send_html(chat_id, text).await;
        return;
    };

    let Some(sk) = SKILLS.iter().find(|s| s.id == sk_id) else {
        let _ = bot
            .send_html(chat_id, "Такого навыка нет. Введите <code>/skills</code> для списка.")
            .await;
        return;
    };

    let level = skills.get(sk_id).and_then(|v| v.as_i64()).unwrap_or(0);
    if level >= 5 {
        let _ = bot
            .send_html(chat_id, "Этот навык уже прокачан до максимума!")
            .await;
        return;
    }

    let price = sk.base_price * (level + 1);
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if balance < price {
        let _ = bot
            .send_html(chat_id, format!("Недостаточно средств. Нужно {price} сыроежек."))
            .await;
        return;
    }

    skills.insert(sk_id.to_string(), json!(level + 1));
    data["balance"] = json!(balance - price);
    data["skills"] = Value::Object(skills);

    state.user_mgr.set_in_cache(eff_cid, user_id, data).await;
    state.user_mgr.mark_dirty(eff_cid, user_id);
    drop(_guard);
    let _ = state
        .user_mgr
        .flush_user_cache_immediately(eff_cid, user_id)
        .await;

    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🎉 Вы успешно прокачали навык <b>{}</b> до {} уровня!",
                sk.name,
                level + 1
            ),
        )
        .await;
}
