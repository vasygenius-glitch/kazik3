use std::time::Duration;

use kazik_tg::{BotClient, Message, SendMessageParams};
use serde_json::json;

use crate::escape::escape_html;
use crate::state::AppState;
use crate::utils::{check_maintenance, format_spaces};

pub async fn handle_creator_pm_text(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
) -> bool {
    if !message.chat.is_private() {
        return false;
    }
    let Some(user) = &message.from else { return false };
    if !state.config.creator_ids.contains(&user.id) {
        return false;
    }

    let raw = message.content_text().trim();
    let lower = raw.to_lowercase();
    if lower != "creator" && !lower.starts_with("creator ") {
        return false;
    }

    let args: Vec<&str> = raw.split_whitespace().collect();
    if args.len() < 2 {
        return false;
    }
    let subcmd = args[1].to_lowercase();

    match subcmd.as_str() {
        "help" | "помощь" => {
            let text = "👑 <b>Панель Создателя (Управление в ЛС)</b>\n\n\
                <code>creator chats</code> — список всех чатов в белом списке (с ID)\n\
                <code>creator info [chat_id] [user_id]</code> — полная статистика игрока\n\
                <code>creator setbal [chat_id] [user_id] [сумма]</code> — установить точный баланс\n\
                <code>creator givebal [chat_id] [user_id] [сумма]</code> — начислить/отнять сыроежки\n\
                <code>creator vip [chat_id] [user_id] [on/off]</code> — выдать/забрать VIP\n\
                <code>creator self [chat_id] [сумма]</code> — выдать сыроежки себе в группе\n\
                <code>creator broadcast [текст]</code> — рассылка во ВСЕ активные чаты бота\n\
                <code>creator maintenance [on/off]</code> — включить/выключить режим тех. работ\n\
                <code>/reset_game</code> — сбросить зависшие дуэли/игры в чатах";
            let _ = bot.send_html(message.chat.id, text).await;
        }
        "chats" => {
            let wl = state.get_whitelist(false).await;
            if wl.is_empty() {
                let _ = bot.send_html(message.chat.id, "📭 Белый список чатов пуст.").await;
                return true;
            }
            let mut text = String::from("📋 <b>Список чатов в базе (Белый список):</b>\n\n");
            for (cid, title) in wl {
                text.push_str(&format!("• <b>{}</b> — <code>{cid}</code>\n", escape_html(&title)));
            }
            let _ = bot.send_html(message.chat.id, text).await;
        }
        "broadcast" => {
            let Some(pos) = raw.to_lowercase().find("broadcast") else {
                return true;
            };
            let after = raw[pos + "broadcast".len()..].trim();
            if after.is_empty() {
                let _ = bot
                    .send_html(message.chat.id, "Использование: <code>creator broadcast [текст]</code>")
                    .await;
                return true;
            }
            let wl = state.get_whitelist(false).await;
            let _ = bot
                .send_html(
                    message.chat.id,
                    format!("📢 Начинаю рассылку по <b>{}</b> чатам...", wl.len()),
                )
                .await;
            let mut success = 0usize;
            for cid in wl.keys() {
                if bot
                    .send_message(SendMessageParams::new(*cid, format!("📢 <b>ОБЪЯВЛЕНИЕ ОТ СОЗДАТЕЛЯ:</b>\n\n{after}")))
                    .await
                    .is_ok()
                {
                    success += 1;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let _ = bot
                .send_html(
                    message.chat.id,
                    format!("✅ Рассылка завершена! Доставлено в <b>{success}/{}</b> чатов.", wl.len()),
                )
                .await;
        }
        "maintenance" => {
            if args.len() < 3 {
                let cur = check_maintenance(&state.db, &state.cache).await;
                let st = if cur { "🔴 ВКЛЮЧЕН" } else { "🟢 ВЫКЛЮЧЕН" };
                let _ = bot
                    .send_html(
                        message.chat.id,
                        format!(
                            "🛠 Текущий статус тех. работ: {st}\nИспользование: <code>creator maintenance on/off</code>"
                        ),
                    )
                    .await;
                return true;
            }
            let val = matches!(args[2].to_lowercase().as_str(), "on" | "вкл" | "1" | "true");
            let _ = state
                .db
                .set_doc("bot_settings/maintenance", json!({ "active": val }), true)
                .await;
            state.cache.set("maintenance_mode", json!(val), Some(60.0));
            let msg = if val {
                "🔴 <b>РЕЖИМ ТЕХНИЧЕСКИХ РАБОТ ВКЛЮЧЕН!</b> Игроки больше не могут использовать команды."
            } else {
                "🟢 <b>РЕЖИМ ТЕХНИЧЕСКИХ РАБОТ ВЫКЛЮЧЕН!</b> Бот работает в штатном режиме."
            };
            let _ = bot.send_html(message.chat.id, msg).await;
        }
        "setbal" => {
            if args.len() < 5 {
                let _ = bot
                    .send_html(
                        message.chat.id,
                        "Использование: <code>creator setbal [chat_id] [user_id] [сумма]</code>",
                    )
                    .await;
                return true;
            }
            let (Ok(cid), Ok(uid), Ok(amount)) = (
                args[2].parse::<i64>(),
                args[3].parse::<i64>(),
                args[4].parse::<i64>(),
            ) else {
                let _ = bot.send_html(message.chat.id, "❌ Ошибка формата чисел.").await;
                return true;
            };
            let _ = state
                .user_mgr
                .update_user_field(cid, uid, "balance", json!(amount))
                .await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, uid).await;
            let _ = bot
                .send_html(
                    message.chat.id,
                    format!(
                        "✅ Баланс игрока <code>{uid}</code> в чате <code>{cid}</code> установлен на <b>{}</b> сыроежек.",
                        format_spaces(amount)
                    ),
                )
                .await;
        }
        "givebal" => {
            if args.len() < 5 {
                let _ = bot
                    .send_html(
                        message.chat.id,
                        "Использование: <code>creator givebal [chat_id] [user_id] [сумма]</code>",
                    )
                    .await;
                return true;
            }
            let (Ok(cid), Ok(uid), Ok(amount)) = (
                args[2].parse::<i64>(),
                args[3].parse::<i64>(),
                args[4].parse::<i64>(),
            ) else {
                let _ = bot.send_html(message.chat.id, "❌ Ошибка формата чисел.").await;
                return true;
            };
            match state.user_mgr.update_user_balance(cid, uid, amount, None).await {
                Ok(Some(new_b)) => {
                    let _ = bot
                        .send_html(
                            message.chat.id,
                            format!(
                                "✅ Баланс игрока <code>{uid}</code> в чате <code>{cid}</code> изменён на {amount:+}.\nНовый баланс: <b>{}</b>",
                                format_spaces(new_b)
                            ),
                        )
                        .await;
                }
                _ => {
                    let _ = bot.send_html(message.chat.id, "❌ Ошибка при изменении баланса.").await;
                }
            }
        }
        "self" => {
            if args.len() < 4 {
                let _ = bot
                    .send_html(
                        message.chat.id,
                        "Использование: <code>creator self [chat_id] [сумма]</code>",
                    )
                    .await;
                return true;
            }
            let (Ok(cid), Ok(amount)) = (args[2].parse::<i64>(), args[3].parse::<i64>()) else {
                let _ = bot.send_html(message.chat.id, "❌ Ошибка формата чисел.").await;
                return true;
            };
            if let Ok(Some(new_b)) = state
                .user_mgr
                .update_user_balance(cid, user.id, amount, None)
                .await
            {
                let _ = bot
                    .send_html(
                        message.chat.id,
                        format!(
                            "👑 Вы начислили себе <b>{amount:+}</b> сыроежек в чате <code>{cid}</code>.\nВаш баланс: <b>{}</b>",
                            format_spaces(new_b)
                        ),
                    )
                    .await;
            }
        }
        "vip" => {
            if args.len() < 5 {
                let _ = bot
                    .send_html(
                        message.chat.id,
                        "Использование: <code>creator vip [chat_id] [user_id] [on/off]</code>",
                    )
                    .await;
                return true;
            }
            let (Ok(cid), Ok(uid)) = (args[2].parse::<i64>(), args[3].parse::<i64>()) else {
                let _ = bot.send_html(message.chat.id, "❌ Ошибка формата ID.").await;
                return true;
            };
            let val = matches!(args[4].to_lowercase().as_str(), "on" | "вкл" | "1" | "true");
            let _ = state
                .user_mgr
                .update_user_field(cid, uid, "is_vip", json!(val))
                .await;
            let _ = bot.send_html(message.chat.id, format!("👑 VIP статус игрока <code>{uid}</code> в чате <code>{cid}</code> изменен на: <b>{val}</b>.")).await;
        }
        "info" => {
            if args.len() < 4 {
                let _ = bot
                    .send_html(
                        message.chat.id,
                        "Использование: <code>creator info [chat_id] [user_id]</code>",
                    )
                    .await;
                return true;
            }
            let (Ok(cid), Ok(uid)) = (args[2].parse::<i64>(), args[3].parse::<i64>()) else {
                let _ = bot.send_html(message.chat.id, "❌ Ошибка формата ID.").await;
                return true;
            };
            let Ok(data) = state.user_mgr.get_user_data(cid, uid, None, None).await else {
                let _ = bot.send_html(message.chat.id, "❌ Не удалось загрузить профиль.").await;
                return true;
            };
            let full_name = escape_html(data.get("full_name").and_then(|v| v.as_str()).unwrap_or("Неизвестно"));
            let uname = escape_html(data.get("username").and_then(|v| v.as_str()).unwrap_or("нет"));
            let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
            let dep = data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
            let rep = data.get("reputation").and_then(|v| v.as_i64()).unwrap_or(0);
            let vip = data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false);
            let banker = data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false);
            let banned = data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false);
            let debts = data.get("debts").and_then(|v| v.as_object()).map(|o| o.len()).unwrap_or(0);
            let warns = data.get("warns").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
            let pet_id = data.get("pet").and_then(|v| v.get("id")).and_then(|v| v.as_str()).unwrap_or("Нет");
            let inv_len = data.get("inventory").and_then(|v| v.as_object()).map(|o| o.len()).unwrap_or(0);

            let text = format!(
                "👤 <b>ИНФОРМАЦИЯ ОБ ИГРОКЕ:</b>\n\
                 Чат: <code>{cid}</code> | Юзер: <code>{uid}</code>\n\
                 Имя: {full_name} (@{uname})\n\n\
                 💰 Баланс: <b>{}</b> сыр.\n\
                 🏛 Депозит: <b>{}</b> сыр.\n\
                 📈 Репутация: {rep}\n\
                 💎 VIP: {vip}\n\
                 🏦 Банкир: {banker}\n\
                 🚫 Бан: {banned}\n\
                 🎒 Предметы: {inv_len} поз.\n\
                 🐾 Питомец: {pet_id}\n\
                 ⚠️ Варны: {warns}/3\n\
                 💸 Долги: {debts} шт.",
                format_spaces(bal),
                format_spaces(dep),
            );
            let _ = bot.send_html(message.chat.id, text).await;
        }
        _ => return false,
    }
    true
}

pub async fn cmd_reset_game(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !state.config.creator_ids.contains(&user.id) {
        return;
    }
    state.active_duels.clear();
    state.active_jackpots.clear();
    state.active_dice_duels.clear();
    state.pending_dice_duels_for_target.clear();
    state.active_hg_games.clear();
    let _ = bot
        .send_html(
            message.chat.id,
            "🔄 <b>Все активные зависшие лобби и игры (дуэли, джекпоты, голодные игры) сброшены.</b>",
        )
        .await;
}
