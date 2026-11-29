use std::sync::Arc;

use kazik_tg::{BotClient, Message};
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::seasons::get_season_config;
use crate::state::AppState;

fn is_valid_promo_code(code: &str) -> bool {
    !code.is_empty()
        && code.chars().count() <= 64
        && code != "."
        && code != ".."
        && !code.contains(['/', '\\', '?', '#', '%', '\0'])
        && !code.chars().any(char::is_whitespace)
}

pub async fn cmd_createpromo(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
) {
    let Some(user) = &message.from else { return };
    if !state.config.creator_ids.contains(&user.id) {
        return;
    }

    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if args.len() < 3 {
        let _ = bot
            .send_html(
                message.chat.id,
                "Использование: <code>/createpromo [код] [награда] [кол-во активаций]</code>",
            )
            .await;
        return;
    }

    let code = args[0].to_uppercase();
    if !is_valid_promo_code(&code) {
        let _ = bot
            .send_html(message.chat.id, "❌ Недопустимый промокод.")
            .await;
        return;
    }
    let (Ok(reward), Ok(max_activations)) = (args[1].parse::<i64>(), args[2].parse::<i64>()) else {
        let _ = bot
            .send_html(
                message.chat.id,
                "Награда и количество активаций должны быть числами.",
            )
            .await;
        return;
    };
    if reward <= 0 || max_activations <= 0 {
        let _ = bot
            .send_html(
                message.chat.id,
                "❌ Награда и количество активаций должны быть строго больше 0.",
            )
            .await;
        return;
    }

    let path = format!("bot_settings/promocodes/active/{code}");
    let _ = state
        .db
        .set_doc(
            &path,
            json!({
                "reward": reward,
                "max_activations": max_activations,
                "used_by": []
            }),
            false,
        )
        .await;

    let _ = bot
        .send_html(
            message.chat.id,
            format!(
                "✅ Промокод <b>{}</b> успешно создан!\nНаграда: {reward} сыроежек\nКоличество активаций: {max_activations}",
                escape_html(&code)
            ),
        )
        .await;
}

pub async fn cmd_promo(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;

    let Some(raw_code) = raw_args.split_whitespace().next() else {
        let _ = bot
            .send_html(chat_id, "Укажите промокод: <code>/promo КОД</code>")
            .await;
        return;
    };
    let code = raw_code.to_uppercase();
    if !is_valid_promo_code(&code) {
        let _ = bot
            .send_html(chat_id, "❌ Некорректный формат промокода.")
            .await;
        return;
    }

    if let Ok(u_data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, None, None)
        .await
    {
        if u_data
            .get("is_banned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return;
        }
    }

    let sick =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, None).await;
    if sick.iter().any(|d| d == "tripper") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Триппер</b>: Временный запрет на активацию любых промокодов. Вылечитесь!",
            )
            .await;
        return;
    }

    // Check existence before allocating a per-code lock to prevent unbounded memory growth.
    let path = format!("bot_settings/promocodes/active/{code}");
    if !matches!(state.db.get_doc(&path).await, Ok(Some(_))) {
        let _ = bot
            .send_html(
                chat_id,
                "❌ Такого промокода не существует или он был удален.",
            )
            .await;
        return;
    }

    let lock = state
        .promo_locks
        .entry(code.clone())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone();
    let _guard = lock.lock().await;

    let Ok(Some(mut p_data)) = state.db.get_doc(&path).await else {
        drop(_guard);
        drop(lock);
        state
            .promo_locks
            .remove_if(&code, |_, v| Arc::strong_count(v) == 1 && v.try_lock().is_ok());
        let _ = bot
            .send_html(
                chat_id,
                "❌ Такого промокода не существует или он был удален.",
            )
            .await;
        return;
    };

    let mut used_by: Vec<i64> = p_data
        .get("used_by")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default();
    let max_act = p_data
        .get("max_activations")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .max(0) as usize;
    let reward = p_data.get("reward").and_then(|v| v.as_i64()).unwrap_or(0);
    if max_act == 0 || reward <= 0 {
        let _ = bot
            .send_html(chat_id, "❌ Этот промокод больше не действителен.")
            .await;
        return;
    }

    if used_by.contains(&user_id) {
        let _ = bot
            .send_html(chat_id, "❌ Вы уже активировали этот промокод!")
            .await;
        return;
    }
    if used_by.len() >= max_act {
        let _ = bot
            .send_html(
                chat_id,
                "❌ Этот промокод больше не действителен (превышен лимит активаций).",
            )
            .await;
        return;
    }

    used_by.push(user_id);
    p_data["used_by"] = Value::Array(used_by.into_iter().map(|id| json!(id)).collect());
    if state.db.set_doc(&path, p_data, true).await.is_err() {
        let _ = bot
            .send_html(
                chat_id,
                "❌ Произошла ошибка при активации промокода. Попробуйте позже.",
            )
            .await;
        return;
    }
    drop(_guard);
    drop(lock);
    state
        .promo_locks
        .remove_if(&code, |_, v| Arc::strong_count(v) == 1 && v.try_lock().is_ok());

    let mut final_reward = reward;
    if state.config.summer_courage_enabled {
        let cfg = get_season_config(&state.db, &state.cache).await;
        if cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false)
            && cfg.get("id").and_then(|v| v.as_str()) == Some("summer")
        {
            final_reward = (reward as f64 * (1.0 + state.config.summer_deposit_boost)) as i64;
        }
    }

    let _ = state
        .user_mgr
        .update_user_balance(chat_id, user_id, final_reward, None)
        .await;

    let bonus_text = if final_reward > reward {
        format!(
            " (включая летний бонус +{}%)",
            (state.config.summer_deposit_boost * 100.0) as i64
        )
    } else {
        String::new()
    };
    let _ = bot
        .send_html(
            chat_id,
            format!(
                "🎉 Вы успешно активировали промокод <b>{}</b> и получили <b>{final_reward}</b> сыроежек!{bonus_text}",
                escape_html(&code)
            ),
        )
        .await;
}
