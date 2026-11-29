use kazik_db::user_manager::now_secs;
use kazik_tg::{BotClient, Message};
use serde_json::json;

use crate::state::AppState;

pub struct PetSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub price: i64,
    pub bonus: &'static str,
}

pub const PETS_SHOP: &[PetSpec] = &[
    PetSpec { id: "hamster", name: "🐹 Хомяк", price: 500_000, bonus: "Приносит 500 сыроежек каждый день на халяву" },
    PetSpec { id: "cat", name: "🐱 Кот", price: 1_000_000, bonus: "Дает +20% к заработку на /work" },
    PetSpec { id: "dog", name: "🐶 Собака", price: 2_000_000, bonus: "Снижает глобальный налог на 5%" },
    PetSpec { id: "fox", name: "🦊 Лиса", price: 15_000_000, bonus: "Дает +15% к успеху кражи /steal" },
    PetSpec { id: "dragon", name: "🐉 Дракон", price: 50_000_000, bonus: "Дает +10% к победе в /crime и защищает от коллекторов!" },
    PetSpec { id: "unicorn", name: "🦄 Единорог", price: 150_000_000, bonus: "Дает +10% к шансу победы во всех казино-играх!" },
];

pub async fn cmd_pets(bot: &BotClient, message: &Message) {
    let mut text = String::from("🐾 <b>Зоомагазин Питомцев:</b>\n\n");
    for p in PETS_SHOP {
        text.push_str(&format!(
            "{} — {} сыр.\n<i>{}</i>\nКупить: <code>/buypet {}</code>\n\n",
            p.name, p.price, p.bonus, p.id
        ));
    }
    text.push_str("⚠️ Питомца нужно кормить раз в день командой <code>/feed</code>, иначе он сбежит!");
    let _ = bot.send_html(message.chat.id, text).await;
}

pub async fn cmd_buypet(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;

    let Some(pet_arg) = raw_args.split_whitespace().next() else {
        let _ = bot.send_html(chat_id, "Укажите ID питомца.").await;
        return;
    };
    let pet_id = pet_arg.to_lowercase();
    let Some(pet_spec) = PETS_SHOP.iter().find(|p| p.id == pet_id) else {
        let _ = bot.send_html(chat_id, "Такого питомца нет в магазине.").await;
        return;
    };

    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, user_id);
    let lock = state.user_mgr.get_user_lock(eff_cid, user_id);
    let _guard = lock.lock().await;

    let Ok(mut data) = state
        .user_mgr
        .get_user_data_locked(eff_cid, user_id, None, None)
        .await
    else {
        return;
    };

    if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        drop(_guard);
        let _ = bot.send_html(chat_id, "🚫 Вы заблокированы.").await;
        return;
    }

    if data.get("pet").is_some_and(|p| p.is_object() && p.get("id").is_some()) {
        drop(_guard);
        let _ = bot
            .send_html(
                chat_id,
                "У вас уже есть питомец! Чтобы купить нового, старый должен сбежать.",
            )
            .await;
        return;
    }

    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if balance < pet_spec.price {
        drop(_guard);
        let _ = bot
            .send_html(
                chat_id,
                format!("Недостаточно средств. Нужно {} сыроежек.", pet_spec.price),
            )
            .await;
        return;
    }

    data["balance"] = json!(balance - pet_spec.price);
    data["pet"] = json!({
        "id": pet_spec.id,
        "last_fed": now_secs() as i64
    });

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
                "🎉 Вы успешно купили питомца: <b>{}</b>!\nНе забывайте кормить его командой <code>/feed</code>!",
                pet_spec.name
            ),
        )
        .await;
}

pub async fn cmd_feed(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;

    let Ok(data) = state.user_mgr.get_user_data(chat_id, user_id, None, None).await else {
        return;
    };
    let Some(mut pet) = data
        .get("pet")
        .and_then(|v| v.as_object())
        .filter(|m| m.contains_key("id"))
        .cloned()
    else {
        let _ = bot.send_html(chat_id, "У вас нет питомца.").await;
        return;
    };

    let current_time = now_secs() as i64;
    let last_fed = pet.get("last_fed").and_then(|v| v.as_i64()).unwrap_or(0);

    if current_time - last_fed > 86400 * 2 {
        let _ = state
            .user_mgr
            .update_user_field(chat_id, user_id, "pet", json!(null))
            .await;
        let _ = bot
            .send_html(
                chat_id,
                "😢 Ваш питомец так долго голодал, что сбежал от вас...",
            )
            .await;
        return;
    }

    if current_time - last_fed < 3600 * 12 {
        let _ = bot
            .send_html(chat_id, "Ваш питомец еще не проголодался.")
            .await;
        return;
    }

    let food_price = 5000_i64;
    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if balance < food_price {
        let _ = bot
            .send_html(
                chat_id,
                format!("Еда для питомца стоит {food_price} сыроежек. У вас нет денег!"),
            )
            .await;
        return;
    }

    let _ = state
        .user_mgr
        .update_user_balance(chat_id, user_id, -food_price, None)
        .await;
    pet.insert("last_fed".to_string(), json!(current_time));
    let _ = state
        .user_mgr
        .update_user_field(chat_id, user_id, "pet", serde_json::Value::Object(pet))
        .await;

    let _ = bot
        .send_html(
            chat_id,
            "🍗 Вы покормили своего питомца! Он счастлив и готов приносить бонусы.",
        )
        .await;
}
