use std::path::Path;
use std::sync::Arc;

use bytes::Bytes;
use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, Message,
    SendMessageParams,
};
use rand::Rng;
use serde_json::{json, Map, Value};
use tracing::warn;

use crate::backup_system::{backup_database, decode_backup, restore_database};
use crate::diseases::{find_disease, infect_full_house, DISEASES};
use crate::escape::escape_html;
use crate::handlers::bank::invalidate_bank_cache;
use crate::handlers::cards_system::catalog;
use crate::lock_system::toggle_lock;
use crate::log_system::log_action;
use crate::prestige::{get_tier, get_user_prestige};
use crate::seasons::perform_season_transition;
use crate::shabby_bank::{
    check_and_apply_shabby_decay, format_wadiya_relocation_announcement, get_default_shabby_fields,
    is_shabby_bank, load_shabby_bank_image,
};
use crate::shop_catalog::{
    category_name, dictors_catalog, find_item, preserve_protected_inventory, resolve_dictor_id,
    resolve_item_id, ITEMS,
};
use crate::spy::{disable_spy, disable_spy_all, toggle_spy, toggle_spy_all};
use crate::state::AppState;
use crate::utils::format_spaces;

pub const DICTORS_LIST_LEN: usize = 70;

fn is_creator(state: &AppState, user_id: i64) -> bool {
    state.config.creator_ids.contains(&user_id)
}

pub async fn resolve_user_target(
    state: &AppState,
    chat_id: i64,
    target_str: &str,
    message: Option<&Message>,
) -> Option<(i64, i64, String, String)> {
    if !target_str.trim().is_empty() {
        let clean = target_str.trim().trim_start_matches('@');
        if let Ok(uid) = clean.parse::<i64>() {
            let data = state
                .user_mgr
                .get_user_data(chat_id, uid, None, None)
                .await
                .unwrap_or_else(|_| json!({}));
            let fname = data
                .get("full_name")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("User {uid}"));
            let uname = data
                .get("username")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            return Some((chat_id, uid, fname, uname));
        }
        if let Some((uid, d)) = state
            .user_mgr
            .get_user_by_username_or_id(chat_id, target_str)
            .await
        {
            let fname = d
                .get("full_name")
                .and_then(|v| v.as_str())
                .unwrap_or(clean)
                .to_string();
            let uname = d
                .get("username")
                .and_then(|v| v.as_str())
                .unwrap_or(clean)
                .to_string();
            return Some((chat_id, uid, fname, uname));
        }
        // Fallback: search across all whitelist chats by username
        let clean_low = clean.to_lowercase();
        let wl = state.get_whitelist(false).await;
        for cid in wl.keys() {
            if let Ok(docs) = state
                .db
                .list_collection(&format!("chats/{cid}/users"))
                .await
            {
                for (doc_id, d) in docs {
                    if d.get("username")
                        .and_then(|v| v.as_str())
                        .is_some_and(|u| u.trim_start_matches('@').to_lowercase() == clean_low)
                    {
                        if let Ok(uid) = doc_id.parse::<i64>() {
                            let fname = d
                                .get("full_name")
                                .and_then(|v| v.as_str())
                                .unwrap_or(&clean_low)
                                .to_string();
                            let uname = d
                                .get("username")
                                .and_then(|v| v.as_str())
                                .unwrap_or(&clean_low)
                                .to_string();
                            return Some((chat_id, uid, fname, uname));
                        }
                    }
                }
            }
        }
    }

    if let Some(rep) = message.and_then(|m| m.reply_to_message.as_ref()) {
        if let Some(u) = &rep.from {
            return Some((
                chat_id,
                u.id,
                u.full_name(),
                u.username.clone().unwrap_or_default(),
            ));
        }
    }
    None
}

async fn send_local_photo_or_text(
    bot: &BotClient,
    chat_id: i64,
    file_path: &Path,
    caption: &str,
    fallback_url: Option<&str>,
) {
    if file_path.exists() {
        if let Ok(raw) = tokio::fs::read(file_path).await {
            let fname = file_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("image.png");
            if bot
                .send_photo(chat_id, fname, Bytes::from(raw), Some(caption), None)
                .await
                .is_ok()
            {
                return;
            }
        }
    }
    if let Some(url) = fallback_url {
        if bot
            .send_photo_url(chat_id, url, Some(caption), None)
            .await
            .is_ok()
        {
            return;
        }
    }
    let _ = bot.send_html(chat_id, caption.to_string()).await;
}

pub async fn cmd_setbanker(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;

    let mut target_id = None;
    let mut target_name = String::new();
    if let Some(rep) = message.reply_to_message.as_ref().and_then(|r| r.from.as_ref()) {
        target_id = Some(rep.id);
        target_name = escape_html(&rep.full_name());
    } else if let Some(Ok(uid)) = raw_args.split_whitespace().next().map(str::parse::<i64>) {
        target_id = Some(uid);
        target_name = format!("ID: {uid}");
    }

    let Some(tid) = target_id else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение будущего Банкира или укажите ID: <code>/setbanker [ID]</code>").await;
        return;
    };

    if let Ok(td) = state.user_mgr.get_user_data(chat_id, tid, Some(&target_name), None).await {
        if let Some(fn_) = td.get("full_name").and_then(|v| v.as_str()) {
            target_name = escape_html(fn_);
        }
    }
    let _ = state.user_mgr.update_user_field(chat_id, tid, "is_banker", json!(true)).await;
    let _ = bot.send_html(chat_id, format!(
        "💼 Пользователь <b>{target_name}</b> назначен официальным <b>Банкиром</b>!\nТеперь у него нет доступа к казино и работам, но он получает 50.000.000 в день и может кредитовать игроков."
    )).await;
    log_action(state, format!("💼 <b>Назначен банкир:</b> {} ({}) назначил {target_name} ({tid}) банкиром в чате {chat_id}", user.full_name(), user.id));
}

pub async fn cmd_delbanker(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;

    let mut target_id = None;
    let mut target_name = String::new();
    if let Some(rep) = message.reply_to_message.as_ref().and_then(|r| r.from.as_ref()) {
        target_id = Some(rep.id);
        target_name = escape_html(&rep.full_name());
    } else if let Some(Ok(uid)) = raw_args.split_whitespace().next().map(str::parse::<i64>) {
        target_id = Some(uid);
        target_name = format!("ID: {uid}");
    }

    let Some(tid) = target_id else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение Банкира или укажите ID: <code>/delbanker [ID]</code>").await;
        return;
    };

    if let Ok(td) = state.user_mgr.get_user_data(chat_id, tid, Some(&target_name), None).await {
        if let Some(fn_) = td.get("full_name").and_then(|v| v.as_str()) {
            target_name = escape_html(fn_);
        }
    }
    let _ = state.user_mgr.update_user_field(chat_id, tid, "is_banker", json!(false)).await;
    let _ = bot.send_html(chat_id, format!("❌ Пользователь <b>{target_name}</b> снят с должности Банкира и возвращен к обычной жизни.")).await;
    log_action(state, format!("❌ <b>Снят банкир:</b> {} ({}) снял {target_name} ({tid}) с должности банкира в чате {chat_id}", user.full_name(), user.id));
}

pub async fn cmd_wipe_balances(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        let _ = bot.send_html(message.chat.id, "❌ Отказано в доступе. Только Создатель.").await;
        return;
    }
    if raw_args.split_whitespace().next() != Some("CONFIRM") {
        let _ = bot.send_html(message.chat.id,
            "⚠️ <b>ВНИМАНИЕ! СОФТ-ВАЙП ЭКОНОМИКИ (ТОЛЬКО ДЕНЬГИ)!</b> ⚠️\n\n\
             Это действие обнулит ТОЛЬКО балансы и вклады всех игроков до 500 сыроежек.\n\
             💼 <b>Сохранятся:</b> Машины, бизнесы, питомцы, крипта, кланы, скиллы и долги.\n\n\
             Если вы УВЕРЕНЫ, введите команду:\n\
             <code>/wipe_balances CONFIRM</code>"
        ).await;
        return;
    }
    let Ok(status) = bot.send_html(message.chat.id, "🔄 <i>Начинаю сброс балансов...</i>").await else { return };
    state.user_mgr.clear_user_cache_safely().await;
    let wl = state.get_whitelist(false).await;
    let mut wiped = 0_i64;
    for cid in wl.keys() {
        for (uid, _) in state.db.list_collection(&format!("chats/{cid}/users")).await.unwrap_or_default() {
            let mut m = Map::new();
            m.insert("balance".into(), json!(500));
            m.insert("bank_deposit".into(), json!(0));
            if state.db.update_doc(&format!("chats/{cid}/users/{uid}"), m).await.is_ok() {
                wiped += 1;
            }
        }
    }
    state.user_mgr.discard_user_cache().await;
    let _ = bot.edit_message_text(EditMessageTextParams::new(
        message.chat.id, status.message_id,
        format!("✅ <b>БАЛАНСЫ УСПЕШНО СБРОШЕНЫ!</b>\n\n👤 Обнулено денег у игроков: <b>{wiped}</b>.\nИмущество и инвентари сохранены.")
    )).await;
    log_action(state, format!("🚨🚨🚨 <b>Софт-вайп балансов:</b> {} ({}) сбросил балансы {wiped} игроков", user.full_name(), user.id));
}

pub async fn cmd_addmoney(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let tokens: Vec<&str> = raw_args.split_whitespace().collect();
    if tokens.is_empty() && message.reply_to_message.is_none() {
        let _ = bot.send_html(chat_id, "Использование: <code>/addmoney [@user/ID] &lt;сумма&gt;</code> или ответом на сообщение: <code>/addmoney &lt;сумма&gt;</code>").await;
        return;
    }

    let (target_str, amount_str) = if message.reply_to_message.is_some() {
        ("", tokens.first().copied().unwrap_or(""))
    } else if tokens.len() >= 2 {
        (tokens[0], tokens[1])
    } else if tokens.len() == 1 && tokens[0].trim_start_matches(['-', '+']).chars().all(|c| c.is_ascii_digit()) {
        // single numeric arg -> self
        ("", tokens[0])
    } else {
        let _ = bot.send_html(chat_id, "Укажите сумму: <code>/addmoney [@user/ID] &lt;сумма&gt;</code>").await;
        return;
    };

    let Ok(amount) = amount_str.parse::<i64>() else {
        let _ = bot.send_html(chat_id, "❌ Сумма должна быть целым числом.").await;
        return;
    };

    let resolved = if target_str.is_empty() && message.reply_to_message.is_none() {
        Some((chat_id, user.id, user.full_name(), user.username.clone().unwrap_or_default()))
    } else {
        resolve_user_target(state, chat_id, target_str, Some(message)).await
    };
    let Some((t_cid, t_uid, t_name, _)) = resolved else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден.").await;
        return;
    };
    let _ = state.user_mgr.get_user_data(t_cid, t_uid, Some(&t_name), None).await;
    let _ = state.user_mgr.update_user_balance(t_cid, t_uid, amount, None).await;
    let _ = bot.send_html(chat_id, format!("Выдано {} сыроежек пользователю {}.", format_spaces(amount), escape_html(&t_name))).await;
    log_action(state, format!("💰 <b>Выдача денег:</b> {} ({}) выдал <code>{}</code> сыроежек пользователю {t_name} ({t_uid}) в чате {t_cid}", user.full_name(), user.id, format_spaces(amount)));
}

pub async fn cmd_find_user(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let target_str = raw_args.split_whitespace().next().unwrap_or("");
    let Some((t_cid, t_uid, t_name, t_uname)) = resolve_user_target(state, chat_id, target_str, Some(message)).await else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден. Укажите @username, ID или ответьте на сообщение.").await;
        return;
    };
    let Ok(u_data) = state.user_mgr.get_user_data(t_cid, t_uid, None, None).await else { return };
    let inv_str = u_data.get("inventory").and_then(|v| v.as_object()).map(|m| {
        m.iter().map(|(k, v)| {
            let name = find_item(k).map(|i| i.name).unwrap_or(k);
            format!(" • {name}: <b>{} шт.</b>", v.as_i64().unwrap_or(0))
        }).collect::<Vec<_>>().join("\n")
    }).filter(|s| !s.is_empty()).unwrap_or_else(|| "<i>пусто</i>".to_string());

    let bal = u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let dep = u_data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
    let prest = get_user_prestige(&u_data);
    let _ = bot.send_html(chat_id, format!(
        "🔍 <b>Информация об игроке</b>\n\
         👤 Имя: <b>{}</b> (@{t_uname})\n\
         🆔 ID: <code>{t_uid}</code> | Чат: <code>{t_cid}</code>\n\
         💰 Баланс: <b>{}</b> сыр.\n\
         🏦 Банк: <b>{}</b> сыр.\n\
         🎖 Престиж: <b>{prest}</b>\n\n\
         🎒 <b>Инвентарь:</b>\n{inv_str}",
        escape_html(&t_name), format_spaces(bal), format_spaces(dep)
    )).await;
}

fn render_dictors_page(page: usize) -> (String, kazik_tg::InlineKeyboardMarkup) {
    let list = dictors_catalog();
    let page_size = 10;
    let total_pages = (list.len() + page_size - 1) / page_size;
    let page = page.min(total_pages.saturating_sub(1));
    let start = page * page_size;
    let end = (start + page_size).min(list.len());
    let lines: Vec<String> = list[start..end].iter().map(|(id, title)| format!("• <b>{title}</b> — <code>{id}</code>")).collect();
    let text = format!(
        "🐰 <b>КАТАЛОГ ДИКТОРОВ ТАЙНИЙ БАНИЙ</b> (Всего {} рангов)\n\
         Страница: <b>{}/{total_pages}</b>\n\n{}\n\n\
         💡 <i>Чтобы выдать:</i> <code>/givedictor @username &lt;номер_или_id&gt;</code>\n\
         <i>Пример:</i> <code>/givedictor @Dictor_mladshu 70</code>",
        list.len(), page + 1, lines.join("\n")
    );
    let mut kb = InlineKeyboardBuilder::new();
    if total_pages > 1 {
        let prev = page.saturating_sub(1) + 1;
        let next = (page + 1).min(total_pages - 1) + 1;
        kb = kb.button("◀️ Назад", format!("cr_dictors_p_{prev}"))
            .button(format!("Стр. {}/{total_pages}", page + 1), "db_noop")
            .button("Вперед ▶️", format!("cr_dictors_p_{next}"))
            .adjust(3);
    }
    (text, kb.as_markup())
}

pub async fn cmd_dictors_catalog(bot: &BotClient, message: &Message, raw_args: &str) {
    let page = raw_args.split_whitespace().next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1);
    let (text, markup) = render_dictors_page(page);
    let _ = bot.send_message(SendMessageParams::new(message.chat.id, text).markup(Some(markup))).await;
}

pub async fn cb_dictors_page(bot: &BotClient, cb: &CallbackQuery) {
    let p_str = cb.data.as_deref().unwrap_or("").strip_prefix("cr_dictors_p_").unwrap_or("1");
    let page = p_str.parse::<usize>().unwrap_or(1).saturating_sub(1);
    let (text, markup) = render_dictors_page(page);
    if let Some(m) = &cb.message {
        let _ = bot.edit_message_text(EditMessageTextParams::new(m.chat.id, m.message_id, text).markup(Some(markup))).await;
    }
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

fn parse_target_item_count(
    user_id: i64,
    message: &Message,
    raw_args: &str,
) -> (String, String, i64) {
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if message.reply_to_message.is_some() {
        if args.len() >= 2 && args.last().is_some_and(|s| s.parse::<i64>().is_ok()) {
            let count = args.last().unwrap().parse::<i64>().unwrap_or(1).max(1);
            let item = args[..args.len() - 1].join(" ").to_lowercase();
            return (String::new(), item, count);
        }
        return (String::new(), if args.is_empty() { "70".into() } else { args.join(" ").to_lowercase() }, 1);
    }
    if let Some(first) = args.first() {
        let is_user_ref = first.starts_with('@') || (first.chars().all(|c| c.is_ascii_digit()) && first.len() >= 8);
        if is_user_ref {
            let target = (*first).to_string();
            if args.len() >= 3 && args.last().is_some_and(|s| s.parse::<i64>().is_ok()) {
                let count = args.last().unwrap().parse::<i64>().unwrap_or(1).max(1);
                let item = args[1..args.len() - 1].join(" ").to_lowercase();
                return (target, item, count);
            }
            let item = if args.len() > 1 { args[1..].join(" ").to_lowercase() } else { "70".into() };
            return (target, item, 1);
        }
    }
    let target = user_id.to_string();
    if args.len() >= 2 && args.last().is_some_and(|s| s.parse::<i64>().is_ok()) {
        let count = args.last().unwrap().parse::<i64>().unwrap_or(1).max(1);
        let item = args[..args.len() - 1].join(" ").to_lowercase();
        return (target, item, count);
    }
    (target, if args.is_empty() { "70".into() } else { args.join(" ").to_lowercase() }, 1)
}

pub async fn cmd_give_item(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    if raw_args.trim().is_empty() && message.reply_to_message.is_none() {
        let _ = bot.send_html(chat_id,
            "<b>Использование команды выдачи:</b>\n\n\
             • По нику/ID: <code>/giveitem @username &lt;ID_или_название&gt; [кол-во]</code>\n\
             • По номеру диктора: <code>/givedictor @username &lt;1..70&gt; [кол-во]</code>\n\
             • Выдать ВСЕХ 70 дикторов сразу: <code>/givedictor @username all</code>\n\
             • В ответ на сообщение: <code>/giveitem &lt;ID_или_название&gt; [кол-во]</code>\n\
             • Список всех предметов и ID: <code>/items</code>"
        ).await;
        return;
    }

    let (target_str, mut raw_item, count) = parse_target_item_count(user.id, message, raw_args);
    if raw_item.is_empty() {
        raw_item = "70".to_string();
    }
    let Some((t_cid, t_uid, t_name, t_uname)) = resolve_user_target(state, chat_id, &target_str, Some(message)).await else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден. Проверьте правильность @username или ID.").await;
        return;
    };

    if matches!(raw_item.as_str(), "all" | "все" | "всё") {
        for (d_id, _) in dictors_catalog() {
            let _ = state.user_mgr.add_item_to_inventory(t_cid, t_uid, d_id, count, false).await;
        }
        let _ = state.user_mgr.flush_user_cache_immediately(t_cid, t_uid).await;
        log_action(state, format!("👑 <b>Выдача ВСЕХ дикторов:</b> {} выдал полный комплект из 70 дикторов x{count} для {t_name} ({t_uid})", user.full_name()));
        let _ = bot.send_html(chat_id, format!(
            "👑 <b>ПОЛНЫЙ КОМПЛЕКТ ДИКТОРОВ ВЫДАН!</b>\n\n👤 Получатель: <b>{}</b> (@{t_uname})\n🐰 Выдано: <b>все 70 рангов Дикторов</b> по <b>{count} шт.</b>!",
            escape_html(&t_name)
        )).await;
        return;
    }

    let item_id = resolve_item_id(&raw_item).or_else(|| resolve_dictor_id(&raw_item));
    let Some(item_id) = item_id else {
        let _ = bot.send_html(chat_id, format!("❌ Предмет <code>{}</code> не найден.\nПосмотрите список всех предметов: <code>/items</code>", escape_html(&raw_item))).await;
        return;
    };
    let is_biz = find_item(item_id).is_some_and(|i| matches!(i.action, crate::shop_catalog::ItemAction::Business));
    if matches!(state.user_mgr.add_item_to_inventory(t_cid, t_uid, item_id, count, is_biz).await, Ok(true)) {
        let _ = state.user_mgr.flush_user_cache_immediately(t_cid, t_uid).await;
        let item_name = find_item(item_id).map(|i| i.name).unwrap_or(item_id);
        let _ = bot.send_html(chat_id, format!(
            "✅ <b>Предмет успешно выдан!</b>\n👤 Получатель: <b>{}</b> (@{t_uname})\n🎁 Выдано: <b>{item_name}</b> (<code>{item_id}</code>) x{count} шт.",
            escape_html(&t_name)
        )).await;
        log_action(state, format!("🎁 <b>Выдача предмета Создателем:</b> {} выдал {item_name} x{count} для {t_name} ({t_uid})", user.full_name()));
    } else {
        let _ = bot.send_html(chat_id, format!("❌ Ошибка при выдаче предмета <code>{item_id}</code>.")).await;
    }
}

pub async fn cmd_give_top_dictor(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    let target_s = if message.reply_to_message.is_some() {
        String::new()
    } else if let Some(f) = args.first() {
        (*f).to_string()
    } else {
        user.id.to_string()
    };
    let count = if message.reply_to_message.is_some() {
        args.first().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1).max(1)
    } else {
        args.get(1).and_then(|s| s.parse::<i64>().ok()).unwrap_or(1).max(1)
    };
    let Some((t_cid, t_uid, t_name, t_uname)) = resolve_user_target(state, chat_id, &target_s, Some(message)).await else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден.").await;
        return;
    };
    let top_id = "dictor_antigravity";
    if matches!(state.user_mgr.add_item_to_inventory(t_cid, t_uid, top_id, count, false).await, Ok(true)) {
        let _ = state.user_mgr.flush_user_cache_immediately(t_cid, t_uid).await;
        let top_name = find_item(top_id).map(|i| i.name).unwrap_or("🌌 Антигравитационный диктор");
        log_action(state, format!("👑 <b>Выдача САМОГО КРУТОГО ДИКТОРА:</b> {} выдал {top_name} x{count} для {t_name} ({t_uid})", user.full_name()));
        let _ = bot.send_html(chat_id, format!(
            "👑 <b>САМЫЙ КРУТОЙ ДИКТОР ВО ВСЕЛЕННОЙ ВЫДАН!</b>\n\n\
             👤 Получатель: <b>{}</b> (@{t_uname})\n🆔 ID: <code>{t_uid}</code>\n\n\
             🐰 Диктор: <b>{top_name}</b> (<code>{top_id}</code>)\n\
             🌟 Ранг: <b>#70 / 70 (Максимальный Тир)</b>\n\
             🔢 Количество: <b>{count} шт.</b>\n\
             🛡 <i>Полная 100% защита от всех сбросов, вайпов и престижей!</i>",
            escape_html(&t_name)
        )).await;
    }
}

pub async fn cmd_give_top5_dictors(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    let count = if message.reply_to_message.is_some() {
        args.first().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1).max(1)
    } else {
        args.get(1).and_then(|s| s.parse::<i64>().ok()).unwrap_or(1).max(1)
    };
    let target_s = if message.reply_to_message.is_some() { String::new() } else if let Some(f) = args.first() { (*f).to_string() } else { user.id.to_string() };
    let Some((t_cid, t_uid, t_name, t_uname)) = resolve_user_target(state, chat_id, &target_s, Some(message)).await else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден.").await;
        return;
    };
    let top5 = ["dictor_creation", "dictor_destruction", "dictor_sovereign", "dictor_godlike", "dictor_antigravity"];
    for d_id in top5 {
        let _ = state.user_mgr.add_item_to_inventory(t_cid, t_uid, d_id, count, false).await;
    }
    let _ = state.user_mgr.flush_user_cache_immediately(t_cid, t_uid).await;
    log_action(state, format!("👑 <b>Выдача ТОП-5 ДИКТОРОВ:</b> {} выдал ТОП-5 дикторов x{count} для {t_name} ({t_uid})", user.full_name()));
    let lines: Vec<String> = top5.iter().map(|id| format!(" • {} x{count}", find_item(id).map(|i| i.name).unwrap_or(id))).collect();
    let _ = bot.send_html(chat_id, format!(
        "🌌 <b>ТОП-5 БОЖЕСТВЕННЫХ ДИКТОРОВ ВЫДАНЫ!</b>\n\n👤 Получатель: <b>{}</b> (@{t_uname})\n🆔 ID: <code>{t_uid}</code>\n\n<b>Выданные ранги (66-70):</b>\n{}\n\n🛡 <i>Полная 100% защита от всех сбросов, вайпов и престижей!</i>",
        escape_html(&t_name), lines.join("\n")
    )).await;
}

pub async fn cmd_set_prestige(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if args.is_empty() && message.reply_to_message.is_none() {
        let _ = bot.send_html(chat_id, "<b>Использование:</b> <code>/setprestige @username &lt;0-6&gt;</code>").await;
        return;
    }
    let (target_str, lvl_str) = if message.reply_to_message.is_some() {
        ("", args.first().copied().unwrap_or("0"))
    } else if args.len() >= 2 {
        (args[0], args[1])
    } else {
        let _ = bot.send_html(chat_id, "<b>Использование:</b> <code>/setprestige @username &lt;0-6&gt;</code>").await;
        return;
    };
    let Ok(tier) = lvl_str.parse::<i64>() else {
        let _ = bot.send_html(chat_id, "❌ Укажите ранг престижа от 0 до 6.").await;
        return;
    };
    if !(0..=6).contains(&tier) {
        let _ = bot.send_html(chat_id, "❌ Укажите ранг престижа от 0 до 6.").await;
        return;
    }
    let Some((t_cid, t_uid, t_name, t_uname)) = resolve_user_target(state, chat_id, target_str, Some(message)).await else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден.").await;
        return;
    };
    let _ = state.user_mgr.update_user_field(t_cid, t_uid, "prestige_level", json!(tier)).await;
    state.user_mgr.invalidate_user_cache(t_cid, t_uid).await;
    let (badge, name) = get_tier(tier).map(|t| (t.badge, t.name)).unwrap_or(("▫️", "Обыватель"));
    let _ = bot.send_html(chat_id, format!(
        "🎖 <b>Престиж установлен!</b>\n👤 Игрок: <b>{}</b> (@{t_uname})\n🌟 Новый ранг: <b>[{tier}/6] {badge} {name}</b>",
        escape_html(&t_name)
    )).await;
    log_action(state, format!("🎖 <b>Престиж изменён:</b> {} установил Престиж {tier} для {t_name} ({t_uid})", user.full_name()));
}

pub async fn cmd_del_item(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    if raw_args.trim().is_empty() && message.reply_to_message.is_none() {
        let _ = bot.send_html(chat_id, "Использование: <code>/delitem @username &lt;ID_или_название&gt; [кол-во]</code>").await;
        return;
    }
    let (target_str, raw_item, count) = parse_target_item_count(user.id, message, raw_args);
    let Some((t_cid, t_uid, t_name, _)) = resolve_user_target(state, chat_id, &target_str, Some(message)).await else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден.").await;
        return;
    };
    let Some(item_id) = resolve_item_id(&raw_item).or_else(|| resolve_dictor_id(&raw_item)) else {
        let _ = bot.send_html(chat_id, format!("❌ Предмет <code>{}</code> не найден в каталоге.", escape_html(&raw_item))).await;
        return;
    };
    if matches!(state.user_mgr.remove_item_from_inventory(t_cid, t_uid, item_id, count).await, Ok(true)) {
        let _ = state.user_mgr.flush_user_cache_immediately(t_cid, t_uid).await;
        let item_name = find_item(item_id).map(|i| i.name).unwrap_or(item_id);
        let _ = bot.send_html(chat_id, format!("✅ Изъято {count}x <b>{item_name}</b> (<code>{item_id}</code>) у {}.", escape_html(&t_name))).await;
        log_action(state, format!("🗑 <b>Изъятие предмета:</b> {} изъял {item_name} x{count} у {t_name} ({t_uid})", user.full_name()));
    } else {
        let _ = bot.send_html(chat_id, "❌ У пользователя нет указанного предмета или количества.").await;
    }
}

fn render_items_catalog_page(cat: &str, page: usize) -> (String, kazik_tg::InlineKeyboardMarkup) {
    let items_list: Vec<_> = ITEMS.iter().filter(|i| i.cat == cat).collect();
    let page_size = 10;
    let total_pages = (items_list.len().max(1) + page_size - 1) / page_size;
    let page = page.min(total_pages.saturating_sub(1));
    let start = page * page_size;
    let end = (start + page_size).min(items_list.len());
    let lines: Vec<String> = items_list[start..end].iter().map(|i| format!("• <b>{}</b> — <code>{}</code>", i.name, i.id)).collect();
    let cat_title = category_name(cat);
    let text = format!(
        "📦 <b>КАТАЛОГ ПРЕДМЕТОВ КАЗИНО</b>\n📂 Категория: <b>{cat_title}</b> | Страница: <b>{}/{total_pages}</b>\n\n{}\n\n💡 <i>Чтобы выдать:</i> <code>/giveitem @user &lt;id_или_название&gt; [кол-во]</code>",
        page + 1, lines.join("\n")
    );
    let mut kb = InlineKeyboardBuilder::new()
        .button("🏢 Бизнесы", "cr_itc_biz_0")
        .button("🚗 Машины", "cr_itc_cars_0")
        .button("🌟 Престиж", "cr_itc_prestige_0")
        .button("🎒 Прочее", "cr_itc_other_0")
        .button("🐰 Дикторы", "cr_itc_tayniy_baniy_0");
    if total_pages > 1 {
        let prev = page.saturating_sub(1);
        let next = (page + 1).min(total_pages - 1);
        kb = kb.button("◀️ Назад", format!("cr_itc_{cat}_{prev}"))
            .button(format!("Стр. {}/{total_pages}", page + 1), "db_noop")
            .button("Вперед ▶️", format!("cr_itc_{cat}_{next}"))
            .adjust_rows(&[3, 2, 3]);
    } else {
        kb = kb.adjust_rows(&[3, 2]);
    }
    (text, kb.as_markup())
}

pub async fn cmd_items_catalog(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    let cat_raw = args.first().map(|s| s.to_lowercase()).unwrap_or_else(|| "biz".into());
    let cat = match cat_raw.as_str() {
        "biz" | "cars" | "other" | "prestige" | "tayniy_baniy" | "analog" => cat_raw,
        _ => "biz".into(),
    };
    let page = args.get(1).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1);
    let (text, markup) = render_items_catalog_page(&cat, page);
    let _ = bot.send_message(SendMessageParams::new(message.chat.id, text).markup(Some(markup))).await;
}

pub async fn cb_items_catalog(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    if !is_creator(state, cb.from.id) {
        let _ = bot.answer_callback_query(&cb.id, Some("❌ Доступ только для Создателя."), false).await;
        return;
    }
    let payload = cb.data.as_deref().unwrap_or("").strip_prefix("cr_itc_").unwrap_or("biz_0");
    let (cat, page) = match payload.rsplit_once('_') {
        Some((c, p)) => (c, p.parse::<usize>().unwrap_or(0)),
        None => ("biz", 0),
    };
    let (text, markup) = render_items_catalog_page(cat, page);
    if let Some(m) = &cb.message {
        let _ = bot.edit_message_text(EditMessageTextParams::new(m.chat.id, m.message_id, text).markup(Some(markup))).await;
    }
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cmd_setmoney_or_bank(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
    is_bank: bool,
) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if args.is_empty() && message.reply_to_message.is_none() {
        let cmd = if is_bank { "/setbank" } else { "/setmoney" };
        let _ = bot.send_html(chat_id, format!("Использование: <code>{cmd} [@user/ID] &lt;сумма&gt;</code> или ответом: <code>{cmd} &lt;сумма&gt;</code>")).await;
        return;
    }
    let (target_str, amount_str) = if message.reply_to_message.is_some() {
        ("", args.first().copied().unwrap_or(""))
    } else if args.len() >= 2 {
        (args[0], args[1])
    } else if args.len() == 1 && args[0].chars().all(|c| c.is_ascii_digit()) {
        ("", args[0])
    } else {
        let _ = bot.send_html(chat_id, "Укажите корректную сумму.").await;
        return;
    };
    let Ok(amount) = amount_str.parse::<i64>() else {
        let _ = bot.send_html(chat_id, "❌ Сумма должна быть неотрицательным целым числом.").await;
        return;
    };
    if amount < 0 {
        let _ = bot.send_html(chat_id, "❌ Сумма должна быть неотрицательным целым числом.").await;
        return;
    }
    let resolved = if target_str.is_empty() && message.reply_to_message.is_none() {
        Some((chat_id, user.id, user.full_name(), user.username.clone().unwrap_or_default()))
    } else {
        resolve_user_target(state, chat_id, target_str, Some(message)).await
    };
    let Some((t_cid, t_uid, t_name, _)) = resolved else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден.").await;
        return;
    };
    let _ = state.user_mgr.get_user_data(t_cid, t_uid, Some(&t_name), None).await;
    let field = if is_bank { "bank_deposit" } else { "balance" };
    let _ = state.user_mgr.update_user_field(t_cid, t_uid, field, json!(amount)).await;
    if is_bank {
        let _ = bot.send_html(chat_id, format!("🏛 Банковский депозит {} установлен в {} сыроежек.", escape_html(&t_name), format_spaces(amount))).await;
        log_action(state, format!("🏛 <b>Установка депозита:</b> {} установил депозит {t_name} ({t_uid}) в <code>{}</code> сыроежек в чате {t_cid}", user.full_name(), format_spaces(amount)));
    } else {
        let _ = bot.send_html(chat_id, format!("✅ Баланс пользователя {} установлен в {} сыроежек.", escape_html(&t_name), format_spaces(amount))).await;
        log_action(state, format!("💵 <b>Установка баланса:</b> {} ({}) установил баланс {t_name} ({t_uid}) в <code>{}</code> сыроежек в чате {t_cid}", user.full_name(), user.id, format_spaces(amount)));
    }
}

pub async fn cmd_give_card(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    if raw_args.trim().is_empty() && message.reply_to_message.is_none() {
        let _ = bot.send_html(chat_id, "Использование: <code>/givecard [@user/ID] &lt;id_или_номер_карты&gt; [кол-во]</code>").await;
        return;
    }
    let (target_str, card_query, count) = parse_target_item_count(user.id, message, raw_args);
    let Some((t_cid, t_uid, t_name, _)) = resolve_user_target(state, chat_id, &target_str, Some(message)).await else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден.").await;
        return;
    };
    let cat = catalog();
    let card_id = if let Ok(num) = card_query.parse::<usize>() {
        if cat.by_id.contains_key(&format!("meme_{num}")) {
            Some(format!("meme_{num}"))
        } else {
            cat.sorted_keys.get(num.saturating_sub(1)).cloned()
        }
    } else if cat.by_id.contains_key(&card_query) {
        Some(card_query.clone())
    } else {
        cat.sorted_keys.iter().find(|k| {
            let name_low = cat.by_id[*k].name.to_lowercase();
            k.to_lowercase().contains(&card_query) || name_low.contains(&card_query)
        }).cloned()
    };
    let Some(cid) = card_id else {
        let _ = bot.send_html(chat_id, format!("❌ Карточка <code>{}</code> не найдена (1..{}).", escape_html(&card_query), cat.sorted_keys.len())).await;
        return;
    };
    let Ok(u_data) = state.user_mgr.get_user_data(t_cid, t_uid, None, None).await else { return };
    let mut cards = u_data.get("meme_cards").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    let prev = cards.get(&cid).and_then(|v| v.as_i64()).unwrap_or(0);
    cards.insert(cid.clone(), json!(prev + count));
    let _ = state.user_mgr.update_user_field(t_cid, t_uid, "meme_cards", Value::Object(cards)).await;
    let _ = state.user_mgr.flush_user_cache_immediately(t_cid, t_uid).await;
    let cname = &cat.by_id[&cid].name;
    let _ = bot.send_html(chat_id, format!("🃏 Карточка <b>{cname}</b> (<code>{cid}</code>) x{count} выдана {}!", escape_html(&t_name))).await;
    log_action(state, format!("🃏 <b>Выдача карточки:</b> {} выдал {cname} x{count} для {t_name} ({t_uid})", user.full_name()));
}

pub async fn cmd_give_all_cards(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    let (target_str, count) = if message.reply_to_message.is_some() {
        (String::new(), args.first().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1).max(1))
    } else if let Some(f) = args.first() {
        ((*f).to_string(), args.get(1).and_then(|s| s.parse::<i64>().ok()).unwrap_or(1).max(1))
    } else {
        (user.id.to_string(), 1)
    };
    let Some((t_cid, t_uid, t_name, _)) = resolve_user_target(state, chat_id, &target_str, Some(message)).await else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден.").await;
        return;
    };
    let cat = catalog();
    let Ok(u_data) = state.user_mgr.get_user_data(t_cid, t_uid, None, None).await else { return };
    let mut cards = u_data.get("meme_cards").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    for cid in &cat.sorted_keys {
        let prev = cards.get(cid).and_then(|v| v.as_i64()).unwrap_or(0);
        cards.insert(cid.clone(), json!(prev.max(count)));
    }
    let _ = state.user_mgr.update_user_field(t_cid, t_uid, "meme_cards", Value::Object(cards)).await;
    let _ = state.user_mgr.flush_user_cache_immediately(t_cid, t_uid).await;
    let _ = bot.send_html(chat_id, format!("🃏 Все <b>200 карточек свинок</b> x{count} выданы пользователю {}!", escape_html(&t_name))).await;
    log_action(state, format!("🃏 <b>Выдача всех карточек:</b> {} выдал полную коллекцию карт x{count} для {t_name} ({t_uid})", user.full_name()));
}

pub async fn cmd_creator_heal(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let target_str = if message.reply_to_message.is_some() {
        String::new()
    } else {
        raw_args.split_whitespace().next().map(str::to_string).unwrap_or_else(|| user.id.to_string())
    };
    let Some((t_cid, t_uid, t_name, _)) = resolve_user_target(state, chat_id, &target_str, Some(message)).await else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден.").await;
        return;
    };
    let _ = state.user_mgr.update_user_field(t_cid, t_uid, "diseases", json!({})).await;
    let _ = state.user_mgr.flush_user_cache_immediately(t_cid, t_uid).await;
    let _ = bot.send_html(chat_id, format!("🧼 Пользователь {} полностью исцелён от всех ЗППП!", escape_html(&t_name))).await;
    log_action(state, format!("🧼 <b>Исцеление:</b> {} вылечил все болезни у {t_name} ({t_uid})", user.full_name()));
}

pub async fn cmd_creator_infect(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    if args.is_empty() && message.reply_to_message.is_none() {
        let _ = bot.send_html(chat_id, "Использование: <code>/infect [@user/ID] &lt;id_болезни/fullhouse&gt;</code>").await;
        return;
    }
    let (target_str, disease_str) = if message.reply_to_message.is_some() {
        (String::new(), args.first().map(|s| s.to_lowercase()).unwrap_or_else(|| "syphilis".into()))
    } else if args.len() >= 2 {
        (args[0].to_string(), args[1].to_lowercase())
    } else {
        (user.id.to_string(), args[0].to_lowercase())
    };
    let Some((t_cid, t_uid, t_name, _)) = resolve_user_target(state, chat_id, &target_str, Some(message)).await else {
        let _ = bot.send_html(chat_id, "❌ Пользователь не найден.").await;
        return;
    };
    if matches!(disease_str.as_str(), "fullhouse" | "all" | "все" | "букет") {
        let _ = infect_full_house(&state.config, &state.user_mgr, t_cid, t_uid).await;
        let _ = bot.send_html(chat_id, format!("🤮 Игрок {} заражён полным букетом ЗППП!", escape_html(&t_name))).await;
    } else if let Some(d_info) = find_disease(&disease_str) {
        if let Ok(u_data) = state.user_mgr.get_user_data(t_cid, t_uid, None, None).await {
            let mut cur = u_data.get("diseases").and_then(|v| v.as_object()).cloned().unwrap_or_default();
            cur.insert(disease_str.clone(), json!(now_secs() + 3600.0));
            let _ = state.user_mgr.update_user_field(t_cid, t_uid, "diseases", Value::Object(cur)).await;
            let _ = state.user_mgr.flush_user_cache_immediately(t_cid, t_uid).await;
            let _ = bot.send_html(chat_id, format!("🦠 Игрок {} заражён: <b>{}</b>!", escape_html(&t_name), d_info.name)).await;
        }
    } else {
        let avail: Vec<&str> = DISEASES.iter().map(|d| d.id).collect();
        let _ = bot.send_html(chat_id, format!("❌ Неизвестная болезнь: <code>{}</code>. Доступные: {} или <code>fullhouse</code>", escape_html(&disease_str), avail.join(", "))).await;
    }
}

pub async fn cmd_ban_toggle(state: &AppState, bot: &BotClient, message: &Message, ban: bool) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(rep) = message.reply_to_message.as_ref().and_then(|r| r.from.as_ref()) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение пользователя.").await;
        return;
    };
    let t_name = escape_html(&rep.full_name());
    let _ = state.user_mgr.get_user_data(chat_id, rep.id, Some(&rep.full_name()), None).await;
    let _ = state.user_mgr.update_user_field(chat_id, rep.id, "is_banned", json!(ban)).await;
    state.user_mgr.invalidate_user_cache(chat_id, rep.id).await;
    if ban {
        let _ = bot.send_html(chat_id, "Пользователь забанен в боте.").await;
        log_action(state, format!("🔨 <b>Бан в боте:</b> {} ({}) забанил {t_name} ({}) в чате {chat_id}", user.full_name(), user.id, rep.id));
    } else {
        let _ = bot.send_html(chat_id, "Пользователь разбанен в боте.").await;
        log_action(state, format!("🔓 <b>Разбан в боте:</b> {} ({}) разбанил {t_name} ({}) в чате {chat_id}", user.full_name(), user.id, rep.id));
    }
}

pub async fn cmd_hide_toggle(state: &AppState, bot: &BotClient, message: &Message, hide: bool) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    if let Some(rep) = message.reply_to_message.as_ref().and_then(|r| r.from.as_ref()) {
        let _ = state.user_mgr.update_user_field(chat_id, rep.id, "hide_in_top", json!(hide)).await;
        let _ = bot.send_html(chat_id, if hide { "Пользователь скрыт из топа." } else { "Пользователь теперь отображается в топе." }).await;
    } else {
        let _ = state.user_mgr.update_user_field(chat_id, user.id, "hide_in_top", json!(hide)).await;
        let _ = bot.send_html(chat_id, if hide { "Вы скрыты из топа." } else { "Вы теперь отображаетесь в топе." }).await;
    }
}

pub async fn cmd_vip_toggle(state: &AppState, bot: &BotClient, message: &Message, vip: bool) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let Some(rep) = message.reply_to_message.as_ref().and_then(|r| r.from.as_ref()) else {
        let _ = bot.send_html(chat_id, "Ответьте на сообщение пользователя.").await;
        return;
    };
    let t_name = escape_html(&rep.full_name());
    let _ = state.user_mgr.get_user_data(chat_id, rep.id, Some(&rep.full_name()), None).await;
    let _ = state.user_mgr.update_user_field(chat_id, rep.id, "is_vip", json!(vip)).await;
    if vip {
        let _ = bot.send_html(chat_id, format!("Пользователь {t_name} получил статус 👑 VIP!")).await;
    } else {
        let _ = bot.send_html(chat_id, format!("Пользователь {t_name} лишен статуса VIP.")).await;
    }
}

pub async fn cmd_setrole(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let (target_id, target_name, role_name) = if let Some(rep) = message.reply_to_message.as_ref().and_then(|r| r.from.as_ref()) {
        if raw_args.trim().is_empty() {
            let _ = bot.send_html(chat_id, "Укажите название роли. Пример: <code>/setrole Люцифер</code>").await;
            return;
        }
        (rep.id, rep.full_name(), raw_args.trim().to_string())
    } else {
        let mut parts = raw_args.trim().splitn(2, char::is_whitespace);
        let t_inp = parts.next().unwrap_or("").trim();
        let r_name = parts.next().unwrap_or("").trim();
        if t_inp.is_empty() || r_name.is_empty() {
            let _ = bot.send_html(chat_id, "Использование:\nОтветом на сообщение: <code>/setrole [роль]</code>\nИли: <code>/setrole [ID/username] [роль]</code>").await;
            return;
        }
        let Some((tid, td)) = state.user_mgr.get_user_by_username_or_id(chat_id, t_inp).await else {
            let _ = bot.send_html(chat_id, "❌ Пользователь не найден в базе этого чата.").await;
            return;
        };
        let fname = td.get("full_name").and_then(|v| v.as_str()).unwrap_or("Юзер").to_string();
        (tid, fname, r_name.to_string())
    };
    let r_low = role_name.to_lowercase();
    if (r_low.contains("создатель") || r_low.contains("creator")) && !state.config.creator_ids.contains(&target_id) {
        let _ = bot.send_html(chat_id, "❌ Роль 'Создатель' может быть установлена только для разработчиков бота.").await;
        return;
    }
    let _ = state.user_mgr.update_user_field(chat_id, target_id, "custom_role", json!(role_name)).await;
    state.user_mgr.invalidate_user_cache(chat_id, target_id).await;
    let _ = bot.send_html(chat_id, format!("✅ Пользователю <b>{}</b> выдана особая роль: <b>{}</b>!", escape_html(&target_name), escape_html(&role_name))).await;
    log_action(state, format!("🎭 <b>Выдача роли:</b> {} ({}) выдал роль \"{role_name}\" пользователю {target_name} ({target_id}) в чате {chat_id}", user.full_name(), user.id));
}

pub async fn cmd_delrole(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let chat_id = message.chat.id;
    let (target_id, target_name) = if let Some(rep) = message.reply_to_message.as_ref().and_then(|r| r.from.as_ref()) {
        (rep.id, rep.full_name())
    } else {
        let t_inp = raw_args.trim();
        if t_inp.is_empty() {
            let _ = bot.send_html(chat_id, "Использование:\nОтветом на сообщение: <code>/delrole</code>\nИли: <code>/delrole [ID/username]</code>").await;
            return;
        }
        let Some((tid, td)) = state.user_mgr.get_user_by_username_or_id(chat_id, t_inp).await else {
            let _ = bot.send_html(chat_id, "❌ Пользователь не найден в базе этого чата.").await;
            return;
        };
        (tid, td.get("full_name").and_then(|v| v.as_str()).unwrap_or("Юзер").to_string())
    };
    let _ = state.user_mgr.update_user_field(chat_id, target_id, "custom_role", Value::Null).await;
    state.user_mgr.invalidate_user_cache(chat_id, target_id).await;
    let _ = bot.send_html(chat_id, format!("❌ С пользователя <b>{}</b> снята особая роль.", escape_html(&target_name))).await;
    log_action(state, format!("🎭 <b>Снятие роли:</b> {} ({}) снял роль с пользователя {target_name} ({target_id}) в чате {chat_id}", user.full_name(), user.id));
}

pub async fn cmd_check_id(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let _ = bot.send_html(message.chat.id, format!(
        "👤 Твой ID: <code>{}</code>\n⚙️ В конфиге (CREATOR_ID): <code>{}</code>\n\n<i>Если ID не совпадают, команды Создателя работать не будут!</i>",
        user.id, state.config.creator_id
    )).await;
}

pub async fn cmd_say(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let mut parts = raw_args.trim().splitn(2, char::is_whitespace);
    let (Some(cid_s), Some(txt)) = (parts.next(), parts.next()) else {
        let _ = bot.send_html(message.chat.id, "Использование: <code>/say [id_группы] [сообщение]</code>").await;
        return;
    };
    let Ok(target_cid) = cid_s.parse::<i64>() else {
        let _ = bot.send_html(message.chat.id, "ID группы должен быть числом.").await;
        return;
    };
    match bot.send_message(SendMessageParams::new(target_cid, txt).parse_mode(None)).await {
        Ok(_) => { let _ = bot.send_html(message.chat.id, format!("✅ Сообщение отправлено в группу <code>{target_cid}</code>")).await; }
        Err(e) => { let _ = bot.send_html(message.chat.id, format!("❌ Ошибка отправки: {e}")).await; }
    }
}

pub async fn cmd_rdel(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let parts: Vec<&str> = raw_args.split_whitespace().collect();
    if parts.len() < 2 {
        let _ = bot.send_html(message.chat.id, "Использование: <code>/rdel [id_группы] [id_сообщения]</code>").await;
        return;
    }
    let (Ok(cid), Ok(mid)) = (parts[0].parse::<i64>(), parts[1].parse::<i64>()) else {
        let _ = bot.send_html(message.chat.id, "ID группы и сообщения должны быть числами.").await;
        return;
    };
    match bot.delete_message(cid, mid).await {
        Ok(_) => { let _ = bot.send_html(message.chat.id, format!("✅ Сообщение {mid} удалено из группы {cid}.")).await; }
        Err(e) => { let _ = bot.send_html(message.chat.id, format!("❌ Ошибка удаления: {e}")).await; }
    }
}

pub async fn cmd_rban_unban(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str, ban: bool) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let parts: Vec<&str> = raw_args.split_whitespace().collect();
    if parts.len() < 2 {
        let cmd = if ban { "/rban" } else { "/runban" };
        let _ = bot.send_html(message.chat.id, format!("Использование: <code>{cmd} [id_группы] [id_пользователя]</code>")).await;
        return;
    }
    let (Ok(cid), Ok(uid)) = (parts[0].parse::<i64>(), parts[1].parse::<i64>()) else {
        let _ = bot.send_html(message.chat.id, "ID должны быть числами.").await;
        return;
    };
    let res = if ban {
        bot.ban_chat_member(cid, uid, None).await
    } else {
        bot.unban_chat_member(cid, uid, true).await
    };
    match res {
        Ok(_) => {
            let word = if ban { "забанен" } else { "разбанен" };
            let _ = bot.send_html(message.chat.id, format!("✅ Пользователь {uid} {word} в группе {cid}.")).await;
        }
        Err(e) => { let _ = bot.send_html(message.chat.id, format!("❌ Ошибка: {e}")).await; }
    }
}

pub async fn cmd_getlink(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let Ok(cid) = raw_args.split_whitespace().next().unwrap_or("").parse::<i64>() else {
        let _ = bot.send_html(message.chat.id, "Использование: <code>/getlink [id_группы]</code>").await;
        return;
    };
    match bot.export_chat_invite_link(cid).await {
        Ok(link) => { let _ = bot.send_html(message.chat.id, format!("🔗 Ссылка на группу <code>{cid}</code>:\n{link}")).await; }
        Err(e) => { let _ = bot.send_html(message.chat.id, format!("❌ Ошибка получения ссылки: {e}\n(Нужны права админа)")).await; }
    }
}

pub async fn cmd_spy(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let arg = raw_args.split_whitespace().next().unwrap_or("");
    let target_cid = if arg.is_empty() {
        if message.chat.is_group() { message.chat.id } else {
            let _ = bot.send_html(message.chat.id,
                "Укажите ID группы. Пример: <code>/spy -100123456789</code>\n\
                 Или напишите <code>/spyall</code> для шпионажа за ВСЕМИ группами.\n\
                 Для выключения используйте <code>/unspy [ID]</code> или <code>/unspyall</code>."
            ).await;
            return;
        }
    } else if let Ok(c) = arg.parse::<i64>() { c } else {
        let _ = bot.send_html(message.chat.id, "ID группы должен быть числом.").await;
        return;
    };
    let on = toggle_spy(state, target_cid).await;
    if on {
        let _ = bot.send_html(message.chat.id, format!("👁 Режим шпионажа для группы <code>{target_cid}</code> ВКЛЮЧЕН.\nЧтобы выключить: <code>/unspy {target_cid}</code>")).await;
    } else {
        let _ = bot.send_html(message.chat.id, format!("🙈 Режим шпионажа для группы <code>{target_cid}</code> ВЫКЛЮЧЕН.")).await;
    }
}

pub async fn cmd_unspy(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let arg = raw_args.split_whitespace().next().unwrap_or("");
    let target_cid = if arg.is_empty() {
        if message.chat.is_group() { message.chat.id } else {
            let _ = bot.send_html(message.chat.id, "Укажите ID группы. Пример: <code>/unspy -100123456789</code>").await;
            return;
        }
    } else if let Ok(c) = arg.parse::<i64>() { c } else {
        let _ = bot.send_html(message.chat.id, "ID группы должен быть числом.").await;
        return;
    };
    disable_spy(state, target_cid).await;
    let _ = bot.send_html(message.chat.id, format!("🙈 Режим шпионажа для группы <code>{target_cid}</code> ВЫКЛЮЧЕН.")).await;
}

pub async fn cmd_spyall(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    if toggle_spy_all(state).await {
        let _ = bot.send_html(message.chat.id, "👁👁 <b>ГЛОБАЛЬНЫЙ ШПИОНАЖ ВКЛЮЧЕН!</b>\nЧтобы выключить: <code>/unspyall</code>").await;
    } else {
        let _ = bot.send_html(message.chat.id, "🙈 <b>Глобальный шпионаж ВЫКЛЮЧЕН.</b>").await;
    }
}

pub async fn cmd_unspyall(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    disable_spy_all(state).await;
    let _ = bot.send_html(message.chat.id, "🙈 <b>Глобальный шпионаж ВЫКЛЮЧЕН.</b>").await;
}

pub async fn cmd_allow(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let mut parts = raw_args.trim().splitn(2, char::is_whitespace);
    let Some(cid_s) = parts.next().filter(|s| !s.is_empty()) else {
        let _ = bot.send_html(message.chat.id, "Укажите ID группы. Пример: <code>/allow -100123456789 Название</code>").await;
        return;
    };
    let Ok(cid) = cid_s.parse::<i64>() else {
        let _ = bot.send_html(message.chat.id, "ID группы должен быть числом.").await;
        return;
    };
    let mut title = parts.next().unwrap_or("Unknown Group").trim().to_string();
    if let Ok(ch) = bot.get_chat(cid).await {
        if let Some(t) = ch.title {
            title = t;
        }
    }
    if state.add_to_whitelist(cid, &title).await {
        let _ = bot.send_html(message.chat.id, format!("✅ Группа <b>{}</b> (<code>{cid}</code>) добавлена в белый список.", escape_html(&title))).await;
    } else {
        let _ = bot.send_html(message.chat.id, format!("Группа <code>{cid}</code> уже в белом списке.")).await;
    }
}

pub async fn cmd_disallow(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let Ok(cid) = raw_args.split_whitespace().next().unwrap_or("").parse::<i64>() else {
        let _ = bot.send_html(message.chat.id, "Укажите ID группы. Пример: <code>/disallow -100123456789</code>").await;
        return;
    };
    if state.remove_from_whitelist(cid).await {
        let _ = bot.send_html(message.chat.id, format!("❌ Группа <code>{cid}</code> удалена из белого списка.")).await;
    } else {
        let _ = bot.send_html(message.chat.id, format!("Группы <code>{cid}</code> нет в белом списке.")).await;
    }
}

pub async fn cmd_whitelist(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let wl = state.get_whitelist(false).await;
    if wl.is_empty() {
        let _ = bot.send_html(message.chat.id, "Белый список пуст.").await;
        return;
    }
    let mut text = String::from("📝 <b>Разрешенные группы:</b>\n\n");
    for (cid, title) in wl {
        text.push_str(&format!("• <b>{}</b>\n<code>{cid}</code>\n\n", escape_html(&title)));
    }
    let _ = bot.send_html(message.chat.id, text).await;
}

pub async fn cmd_setchance(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let parts: Vec<&str> = raw_args.split_whitespace().collect();
    if parts.len() < 2 {
        let _ = bot.send_html(message.chat.id,
            "Использование: <code>/setchance [игра] [процент]</code>\n\
             Доступные игры: <code>slots</code>, <code>cups</code>, <code>roulette</code>, <code>blackjack</code>, <code>baccarat</code>, <code>craps</code>, <code>poker</code>, <code>crash</code>\n\
             Процент: 0-100 (установите -1 для честного рандома).\n\
             Пример: <code>/setchance slots 50</code>"
        ).await;
        return;
    }
    let gname = parts[0].to_lowercase();
    let valid = ["slots", "cups", "roulette", "blackjack", "baccarat", "craps", "poker", "crash"];
    if !valid.contains(&gname.as_str()) {
        let _ = bot.send_html(message.chat.id, format!("Неизвестная игра. Доступные: {}", valid.join(", "))).await;
        return;
    }
    let Ok(pct) = parts[1].parse::<i64>() else {
        let _ = bot.send_html(message.chat.id, "Процент должен быть числом.").await;
        return;
    };
    if !(-1..=100).contains(&pct) {
        let _ = bot.send_html(message.chat.id, "Процент должен быть от -1 до 100.").await;
        return;
    }
    state.chances.set_game_chance(Arc::clone(&state.db), &gname, pct).await;
    if pct == -1 {
        let _ = bot.send_html(message.chat.id, format!("Для игры <b>{gname}</b> установлен честный рандом.")).await;
    } else {
        let _ = bot.send_html(message.chat.id, format!("Для игры <b>{gname}</b> установлен принудительный шанс победы: <b>{pct}%</b>")).await;
    }
}

pub async fn cmd_info(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let Some(rep) = message.reply_to_message.as_ref().and_then(|r| r.from.as_ref()) else {
        let _ = bot.send_html(message.chat.id, "Ответьте на сообщение пользователя.").await;
        return;
    };
    let chat_id = message.chat.id;
    let Ok(data) = state.user_mgr.get_user_data(chat_id, rep.id, Some(&rep.full_name()), None).await else { return };
    let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let vip = if data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) { "Да 👑" } else { "Нет" };
    let ban = if data.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) { "Да 🚫" } else { "Нет" };
    let inv = data.get("inventory").and_then(|v| v.as_object()).map(|m| {
        m.iter().map(|(k, v)| format!("{k}: {}", v.as_i64().unwrap_or(0))).collect::<Vec<_>>().join(", ")
    }).filter(|s| !s.is_empty()).unwrap_or_else(|| "Пусто".to_string());
    let _ = bot.send_html(chat_id, format!(
        "📊 <b>Информация о пользователе {}</b>\n\nID: <code>{}</code>\nБаланс: {bal} сыроежек\nVIP статус: {vip}\nБан: {ban}\nИнвентарь: {inv}",
        escape_html(&rep.full_name()), rep.id
    )).await;
}

pub async fn cmd_nalog(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let Some(arg) = raw_args.split_whitespace().next() else {
        let _ = bot.send_html(message.chat.id, "Укажите процент налога: <code>/nalog 15</code>").await;
        return;
    };
    let Ok(tax) = arg.parse::<i64>() else {
        let _ = bot.send_html(message.chat.id, "Процент должен быть числом.").await;
        return;
    };
    if !(0..=100).contains(&tax) {
        let _ = bot.send_html(message.chat.id, "Налог должен быть от 0 до 100.").await;
        return;
    }
    state.tax_cache.set_global_tax(Arc::clone(&state.db), tax).await;
    let text = {
        let mut rng = rand::thread_rng();
        let up = [
            format!("⚠️ <b>ВНИМАНИЕ: ЭКОНОМИЧЕСКИЙ КРИЗИС!</b>\nНалоги повышены до <b>{tax}%</b>! Запасайтесь сыроежками!"),
            format!("🏛 <b>УКАЗ ГУБЕРНАТОРА:</b>\nКазна пустеет. Налоги увеличены до <b>{tax}%</b>."),
            format!("💼 <b>НОВОСТИ ЭКОНОМИКИ:</b>\nНалоговая ставка выросла! Теперь при переводах удерживается <b>{tax}%</b>."),
        ];
        let down = [
            format!("🎉 <b>ПРАЗДНИК В СТРАНЕ!</b>\nНалоги снижены до <b>{tax}%</b>! Время переводить сыроежки!"),
            format!("🏛 <b>УКАЗ ГУБЕРНАТОРА:</b>\nЭкономика процветает. Налоги уменьшены до <b>{tax}%</b>."),
            format!("💼 <b>НОВОСТИ ЭКОНОМИКИ:</b>\nНалоговое бремя ослабло! Теперь при переводах удерживается всего <b>{tax}%</b>."),
        ];
        let idx = rng.gen_range(0..3);
        if tax >= 15 { up[idx].clone() } else { down[idx].clone() }
    };
    let wl = state.get_whitelist(false).await;
    let mut ok_cnt = 0usize;
    for cid in wl.keys() {
        if bot.send_html(*cid, text.clone()).await.is_ok() {
            ok_cnt += 1;
        }
    }
    let _ = bot.send_html(message.chat.id, format!("✅ Налог установлен на {tax}%. Уведомлено {ok_cnt} групп.")).await;
}

pub async fn cmd_wipe_economy(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        let _ = bot.send_html(message.chat.id, "❌ Отказано в доступе. У вас нет прав Создателя для запуска вайпа!").await;
        return;
    }
    if raw_args.split_whitespace().next() != Some("CONFIRM") {
        let _ = bot.send_html(message.chat.id,
            "⚠️ <b>ВНИМАНИЕ! ГЛОБАЛЬНЫЙ ВАЙП ЭКОНОМИКИ!</b> ⚠️\n\n\
             Это действие:\n1. Сбросит баланс всех игроков до 500.\n2. Обнулит банковские счета.\n3. Удалит все бизнесы и машины из инвентарей.\n4. Сбросит все навыки и удалит питомцев.\n5. Простит все долги игроков.\n6. Обнулит казну всех кланов.\n7. Полностью перезапустит крипто-рынок.\n\n\
             <i>(Админки, репутация, браки и варны сохранятся)</i>\n\n\
             Если вы абсолютно УВЕРЕНЫ, введите команду:\n<code>/wipe_economy CONFIRM</code>"
        ).await;
        return;
    }
    let Ok(status) = bot.send_html(message.chat.id, "🔄 <i>Начинаю глобальный сброс экономики... Это займет некоторое время.</i>").await else { return };
    state.user_mgr.clear_user_cache_safely().await;
    let wl = state.get_whitelist(false).await;
    let mut users_wiped = 0_i64;
    let mut clans_wiped = 0_i64;
    for cid in wl.keys() {
        for (uid, u_data) in state.db.list_collection(&format!("chats/{cid}/users")).await.unwrap_or_default() {
            let empty_inv = Map::new();
            let inv_ref = u_data.get("inventory").and_then(|v| v.as_object()).unwrap_or(&empty_inv);
            let kept = preserve_protected_inventory(inv_ref, false);
            let mut m = Map::new();
            m.insert("balance".into(), json!(500));
            m.insert("bank_deposit".into(), json!(0));
            m.insert("inventory".into(), Value::Object(kept));
            m.insert("debts".into(), json!({}));
            m.insert("skills".into(), json!({}));
            m.insert("pet".into(), Value::Null);
            if state.db.set_doc(&format!("chats/{cid}/users/{uid}"), Value::Object(m), true).await.is_ok() {
                users_wiped += 1;
            }
        }
        for (clid, _) in state.db.list_collection(&format!("chats/{cid}/clans")).await.unwrap_or_default() {
            let mut m = Map::new();
            m.insert("treasury".into(), json!(0));
            if state.db.update_doc(&format!("chats/{cid}/clans/{clid}"), m).await.is_ok() {
                clans_wiped += 1;
            }
        }
    }
    let (p1, p2) = { let mut r = rand::thread_rng(); (r.gen_range(100..=500), r.gen_range(100..=500)) };
    let _ = state.db.set_doc("bot_settings/crypto_coins", json!({
        "coins": {
            "chsyr": {"name": "Китайская Сыроежка", "ticker": "CH_SYR", "prices": [p1], "creator": 0},
            "espsyr": {"name": "Испанская Сыроежка", "ticker": "ESP_SYR", "prices": [p2], "creator": 0}
        },
        "last_update": now_secs() as i64
    }), false).await;

    state.user_mgr.discard_user_cache().await;
    state.bank_cache.clear();
    let _ = bot.edit_message_text(EditMessageTextParams::new(
        message.chat.id, status.message_id,
        format!("✅ <b>ЭКОНОМИКА УСПЕШНО СБРОШЕНА!</b>\n\n👤 Обнулено игроков: <b>{users_wiped}</b>\n🛡 Обнулено кланов: <b>{clans_wiped}</b>\n📈 Крипторынок пересоздан с нуля.\n\n<i>Все начали жизнь с чистого листа (баланс 500 сыроежек).</i>")
    )).await;
}

pub async fn cmd_wipe_mid(state: &Arc<AppState>, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        let _ = bot.send_html(message.chat.id, "❌ Отказано в доступе. У вас нет прав Создателя для запуска вайпа!").await;
        return;
    }
    if raw_args.split_whitespace().next() != Some("CONFIRM") {
        let _ = bot.send_html(message.chat.id,
            "⚠️ <b>ВНИМАНИЕ! СРЕДНИЙ ВАЙП ЭКОНОМИКИ (/wipe_mid)!</b> ⚠️\n\n\
             Это действие:\n1. Сбросит баланс наличных всех игроков до 500.\n2. <b>Полностью очистит инвентари</b>.\n3. Перезапустит крипто-рынок.\n\n\
             Если вы абсолютно УВЕРЕНЫ, введите команду:\n<code>/wipe_mid CONFIRM</code>"
        ).await;
        return;
    }
    let Ok(status) = bot.send_html(message.chat.id, "🔄 <b>Вайп запущен в фоновом режиме!</b>\n\n<i>Пожалуйста, подождите...</i>").await else { return };
    let st = Arc::clone(state);
    let chat_id = message.chat.id;
    let status_mid = status.message_id;
    tokio::spawn(async move {
        st.user_mgr.clear_user_cache_safely().await;
        let wl = st.get_whitelist(false).await;
        let mut users_wiped = 0_i64;
        for cid in wl.keys() {
            for (uid, u_data) in st.db.list_collection(&format!("chats/{cid}/users")).await.unwrap_or_default() {
                let empty_inv = Map::new();
                let inv_ref = u_data.get("inventory").and_then(|v| v.as_object()).unwrap_or(&empty_inv);
                let kept = preserve_protected_inventory(inv_ref, false);
                let mut m = Map::new();
                m.insert("balance".into(), json!(500));
                m.insert("inventory".into(), Value::Object(kept));
                m.insert("is_vip".into(), json!(false));
                if st.db.set_doc(&format!("chats/{cid}/users/{uid}"), Value::Object(m), true).await.is_ok() {
                    users_wiped += 1;
                }
            }
        }
        let (p1, p2) = { let mut r = rand::thread_rng(); (r.gen_range(100..=500), r.gen_range(100..=500)) };
        let _ = st.db.set_doc("bot_settings/crypto_coins", json!({
            "coins": {
                "chsyr": {"name": "Китайская Сыроежка", "ticker": "CH_SYR", "prices": [p1], "creator": 0},
                "espsyr": {"name": "Испанская Сыроежка", "ticker": "ESP_SYR", "prices": [p2], "creator": 0}
            },
            "last_update": now_secs() as i64
        }), false).await;
        st.user_mgr.discard_user_cache().await;
        let _ = st.bot.edit_message_text(EditMessageTextParams::new(
            chat_id, status_mid,
            format!("✅ <b>СРЕДНИЙ ВАЙП УСПЕШНО ЗАВЕРШЕН!</b>\n\n👤 Очищено налички и инвентарей у игроков: <b>{users_wiped}</b>\n📈 Крипторынок пересоздан с нуля.\n\n<i>Вклады, долги, кланы и навыки не пострадали.</i>")
        )).await;
    });
}

pub async fn cmd_lockbot(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        let _ = bot.send_html(message.chat.id, "❌ Нет доступа.").await;
        return;
    }
    let Ok(cid) = raw_args.split_whitespace().next().unwrap_or("").parse::<i64>() else {
        let _ = bot.send_html(message.chat.id, "Использование: <code>/lockbot [ID группы]</code>").await;
        return;
    };
    if toggle_lock(state, cid).await {
        let _ = bot.send_html(message.chat.id, format!("🔒 <b>Группа {cid} заблокирована.</b> Бот потребует права администратора для работы.")).await;
    } else {
        let _ = bot.send_html(message.chat.id, format!("🔓 <b>Группа {cid} разблокирована.</b> Бот работает в штатном режиме.")).await;
    }
}

pub async fn cmd_checkadmin(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) {
        let _ = bot.send_html(message.chat.id, "❌ Нет доступа.").await;
        return;
    }
    let Ok(cid) = raw_args.split_whitespace().next().unwrap_or("").parse::<i64>() else {
        let _ = bot.send_html(message.chat.id, "Использование: <code>/checkadmin [ID группы]</code>").await;
        return;
    };
    match bot.get_chat_member(cid, bot.bot_id()).await {
        Ok(m) if matches!(m.status.as_str(), "administrator" | "creator") => {
            let _ = bot.send_html(message.chat.id, format!("✅ Бот <b>является</b> администратором в группе {cid}.")).await;
        }
        Ok(m) => {
            let _ = bot.send_html(message.chat.id, format!("❌ Бот <b>не является</b> администратором в группе {cid}. Текущий статус: {}", m.status)).await;
        }
        Err(e) => {
            let _ = bot.send_html(message.chat.id, format!("❌ Ошибка проверки: {e}")).await;
        }
    }
}

pub async fn cmd_execute(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let Some(rep) = message.reply_to_message.as_ref().and_then(|r| r.from.as_ref()) else {
        let _ = bot.send_html(message.chat.id, "Ответьте на сообщение грешника, которого нужно <b>казнить</b>.").await;
        return;
    };
    let caption = format!(
        "⚖️ <b>ВЫСШАЯ МЕРА НАКАЗАНИЯ!</b>\n\n\
         Пользователь <b>{}</b> (<code>{}</code>) был признан виновным в предательстве и приговорен к <b>казни</b>!\n\n\
         ⚔️ <i>Приговор приведен в исполнение немедленно по воле Создателя.</i>\n\
         💀 Да смилуются боги над его душой!",
        escape_html(&rep.full_name()), rep.id
    );
    let img = Path::new(&state.config.assets_root).join("execution.png");
    send_local_photo_or_text(bot, message.chat.id, &img, &caption, Some("https://i.imgur.com/8Qp4S3q.png")).await;
}

pub async fn cmd_db_backup(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let _ = bot.delete_message(message.chat.id, message.message_id).await;
    let resp = match backup_database(state).await {
        Ok(id) => format!("✅ Резервная копия базы данных успешно создана: <code>{id}</code>"),
        Err(e) => format!("❌ Не удалось создать резервную копию: {e}"),
    };
    let _ = bot.send_html(user.id, resp).await;
}

pub async fn cmd_db_backups(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let _ = bot.delete_message(message.chat.id, message.message_id).await;
    let mut docs = state.db.list_collection("backups").await.unwrap_or_default();
    docs.sort_by_key(|(_, d)| -d.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(0));
    let text = if docs.is_empty() {
        "📭 Список резервных копий пуст.".to_string()
    } else {
        let mut lines = vec!["📅 <b>Доступные резервные копии (за последние 7 дней):</b>\n".to_string()];
        for (bid, d) in docs.into_iter().take(30) {
            let dt = d.get("datetime").and_then(|v| v.as_str()).unwrap_or("Unknown");
            lines.push(format!("• <code>{bid}</code> — {dt} UTC"));
        }
        lines.join("\n")
    };
    let _ = bot.send_html(user.id, text).await;
}

pub async fn cmd_db_restore(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let _ = bot.delete_message(message.chat.id, message.message_id).await;
    let Some(backup_id) = raw_args.split_whitespace().next().filter(|s| !s.is_empty()) else {
        let _ = bot.send_html(user.id, "⚠️ Использование: <code>/db_restore backup_[timestamp]</code>").await;
        return;
    };
    let status = bot.send_html(user.id, format!("🔄 <i>Начинаю восстановление базы данных из {backup_id}...</i>")).await.ok();
    let res = restore_database(state, backup_id).await;
    if let Some(st_msg) = status {
        let txt = match res {
            Ok(_) => format!("✅ База данных успешно восстановлена из резервной копии <code>{backup_id}</code>!"),
            Err(e) => format!("❌ Ошибка восстановления: {e}"),
        };
        let _ = bot.edit_message_text(EditMessageTextParams::new(user.id, st_msg.message_id, txt)).await;
    }
}

pub async fn cmd_banchat(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let target_cid = raw_args
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| if message.chat.id < 0 { Some(message.chat.id) } else { None });
    let Some(cid) = target_cid else {
        let _ = bot
            .send_html(
                message.chat.id,
                "Использование: <code>/banchat [chat_id]</code> (или в самой группе без аргумента).",
            )
            .await;
        return;
    };
    if cid >= 0 {
        let _ = bot.send_html(message.chat.id, "❌ Можно банить только групповые чаты (отрицательный ID).").await;
        return;
    }
    let added = state.ban_chat(cid).await;
    let status = if added {
        format!("⛔️ Группа <code>{cid}</code> добавлена в бан-лист бота и удалена из списка активных чатов.")
    } else {
        format!("ℹ️ Группа <code>{cid}</code> уже находится в бан-листе.")
    };
    let _ = bot.send_html(message.chat.id, status).await;
}

pub async fn cmd_unbanchat(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let target_cid = raw_args
        .split_whitespace()
        .next()
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| if message.chat.id < 0 { Some(message.chat.id) } else { None });
    let Some(cid) = target_cid else {
        let _ = bot
            .send_html(
                message.chat.id,
                "Использование: <code>/unbanchat [chat_id]</code> (или в самой группе без аргумента).",
            )
            .await;
        return;
    };
    if state.unban_chat(cid).await {
        let _ = bot
            .send_html(message.chat.id, format!("✅ Группа <code>{cid}</code> разбанена и снова может пользоваться ботом."))
            .await;
    } else {
        let _ = bot
            .send_html(message.chat.id, format!("ℹ️ Группа <code>{cid}</code> не была в бан-листе."))
            .await;
    }
}

pub async fn cmd_bannedchats(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let banned = state.get_banned_chats(true).await;
    if banned.is_empty() {
        let _ = bot.send_html(message.chat.id, "📋 Список забаненных групп пуст.").await;
        return;
    }
    let mut list: Vec<i64> = banned.into_iter().collect();
    list.sort_unstable();
    let lines: Vec<String> = list.into_iter().map(|c| format!("• <code>{c}</code>")).collect();
    let _ = bot
        .send_html(
            message.chat.id,
            format!("⛔️ <b>Забаненные группы ({}):</b>\n{}", lines.len(), lines.join("\n")),
        )
        .await;
}

pub async fn cmd_chiki_brik(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    let (target_str, pct) = if message.reply_to_message.is_some() {
        ("", args.first().and_then(|s| s.trim_end_matches('%').parse::<i64>().ok()).unwrap_or(50).clamp(1, 100))
    } else if let Some(first) = args.first() {
        (*first, args.get(1).and_then(|s| s.trim_end_matches('%').parse::<i64>().ok()).unwrap_or(50).clamp(1, 100))
    } else {
        ("@Elliot_badMentalHealth", 50)
    };
    let Some((t_cid, t_uid, t_name, t_uname)) = resolve_user_target(state, message.chat.id, target_str, Some(message)).await else {
        let _ = bot.send_html(message.chat.id, "❌ Пользователь не найден.").await;
        return;
    };
    let cur = state.user_mgr.get_user_data(t_cid, t_uid, None, None).await.ok().and_then(|d| d.get("balance").and_then(|v| v.as_i64())).unwrap_or(0);
    let cut = ((cur as i128 * pct as i128) / 100).clamp(0, i64::MAX as i128) as i64;
    if cut > 0 {
        let _ = state.user_mgr.update_user_balance(t_cid, t_uid, -cut, Some(0)).await;
    }
    let mention = if !t_uname.is_empty() { format!("@{t_uname}") } else { format!("<a href=\"tg://user?id={t_uid}\">{}</a>", escape_html(&t_name)) };
    let name_disp = if t_uname.to_lowercase().contains("elliot") || t_name.to_lowercase().contains("elliot") {
        "эллиот".to_string()
    } else {
        escape_html(&t_name)
    };
    let caption = format!("Атятя маленький {name_disp} незя столько денег брать - {pct} процентов тебе малышочек\n\n{mention}");
    let img = Path::new(&state.config.assets_root).join("atyatya.png");
    send_local_photo_or_text(bot, message.chat.id, &img, &caption, None).await;
    log_action(state, format!("⚡ <b>Чикибрик:</b> {} снял {} сыроежек ({pct}%) у {t_name} ({t_uid}) в чате {t_cid}", user.full_name(), format_spaces(cut)));
}

pub async fn cmd_peredumal(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if !is_creator(state, user.id) { return; }
    let args: Vec<&str> = raw_args.split_whitespace().collect();
    let mut target_str = "@Elliot_badMentalHealth".to_string();
    let mut amount = 90_000_000_i64;
    if message.reply_to_message.is_some() {
        target_str.clear();
        if let Some(Ok(a)) = args.first().map(|s| s.parse::<i64>()) { amount = a; }
    } else if let Some(first) = args.first() {
        if let Ok(a) = first.parse::<i64>() {
            amount = a;
        } else {
            target_str = (*first).to_string();
            if let Some(Ok(a)) = args.get(1).map(|s| s.parse::<i64>()) { amount = a; }
        }
    }
    let Some((t_cid, t_uid, t_name, t_uname)) = resolve_user_target(state, message.chat.id, &target_str, Some(message)).await else {
        let _ = bot.send_html(message.chat.id, "❌ Пользователь не найден.").await;
        return;
    };
    let _ = state.user_mgr.update_user_field(t_cid, t_uid, "balance", json!(amount)).await;
    let _ = state.user_mgr.flush_user_cache_immediately(t_cid, t_uid).await;
    let mention = if !t_uname.is_empty() { format!("@{t_uname}") } else { format!("<a href=\"tg://user?id={t_uid}\">{}</a>", escape_html(&t_name)) };
    let m_str = if amount % 1_000_000 == 0 { format!("{}", amount / 1_000_000) } else { format_spaces(amount) };
    let caption = format!("Хотя я епередумал маленький даю тебе {m_str} лямов, чики малышочек\n\n{mention}");
    let img = Path::new(&state.config.assets_root).join("perredumal.png");
    send_local_photo_or_text(bot, message.chat.id, &img, &caption, None).await;
}

pub async fn check_and_send_pending_actions(state: Arc<AppState>) {
    // 1. y1337o_accounts_block_puxxzz
    if let Ok(doc) = state.db.get_doc("system_actions/y1337o_accounts_block_puxxzz").await {
        let sent = doc.as_ref().and_then(|d| d.get("sent").and_then(|v| v.as_bool())).unwrap_or(false);
        if !sent {
            let wl = state.get_whitelist(false).await;
            if let Some((&cid, _)) = wl.iter().find(|(_, t)| {
                let low = t.to_lowercase();
                low.contains("puxxzz") || low.contains("puxx") || low.contains("пукс")
            }) {
                let _ = state.bot.send_html(cid, "У одного человека заблокировали счета").await;
                let _ = state.db.set_doc("system_actions/y1337o_accounts_block_puxxzz", json!({
                    "username": "y1337o", "chat_id": cid, "sent": true, "timestamp": now_secs()
                }), true).await;
            }
        }
    }

    // 2. restore_banks_and_dictors_v1
    if let Ok(doc) = state.db.get_doc("system_actions/restore_banks_and_dictors_v1").await {
        let sent = doc.as_ref().and_then(|d| d.get("sent").and_then(|v| v.as_bool())).unwrap_or(false);
        if !sent {
            let ny_ts = state.db.get_doc("system_actions/new_year_prep_reset_v1").await.ok().flatten()
                .and_then(|d| d.get("timestamp").and_then(|v| v.as_f64())).unwrap_or(0.0);
            let mut candidates: Vec<(bool, bool, f64, Value, String)> = Vec::new();
            for (bid, bdoc) in state.db.list_collection("backups").await.unwrap_or_default() {
                let ts = bdoc.get("timestamp").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let Some(payload) = bdoc.get("payload").and_then(|v| v.as_str()) else { continue };
                let Ok(decoded) = decode_backup(payload) else { continue };
                let Some(chats) = decoded.get("chats").and_then(|v| v.as_object()) else { continue };
                let has_banks = chats.values().any(|s| s.get("banks").and_then(|v| v.as_object()).is_some_and(|m| !m.is_empty()));
                let has_dictors = chats.values().any(|s| {
                    s.get("users").and_then(|v| v.as_object()).is_some_and(|um| {
                        um.values().any(|u| u.get("inventory").and_then(|v| v.as_object()).is_some_and(|inv| inv.keys().any(|k| k.starts_with("dictor_"))))
                    })
                });
                if has_banks || has_dictors {
                    let pre = ny_ts <= 0.0 || ts < ny_ts;
                    candidates.push((pre, has_banks && has_dictors, ts, decoded, bid));
                }
            }
            candidates.sort_by(|a, b| (b.0, b.1, b.2.to_bits()).cmp(&(a.0, a.1, a.2.to_bits())));
            let mut restored_dictor_users = 0_i64;
            let mut restored_banks = 0_i64;
            let mut used_bid: Option<String> = None;
            let now_i = now_secs() as i64;
            if let Some((_, _, _, bdata, bid)) = candidates.into_iter().next() {
                used_bid = Some(bid);
                if let Some(chats) = bdata.get("chats").and_then(|v| v.as_object()) {
                    for (cid_str, sections) in chats {
                        let cid_int = cid_str.parse::<i64>().unwrap_or(0);
                        if let Some(users) = sections.get("users").and_then(|v| v.as_object()) {
                            for (uid_str, u_fields) in users {
                                let Some(old_inv) = u_fields.get("inventory").and_then(|v| v.as_object()) else { continue };
                                let old_dictors: Vec<(String, i64)> = old_inv.iter()
                                    .filter(|(k, v)| k.starts_with("dictor_") && v.as_i64().unwrap_or(0) > 0)
                                    .map(|(k, v)| (k.clone(), v.as_i64().unwrap_or(0)))
                                    .collect();
                                if old_dictors.is_empty() { continue; }
                                let mut cur_inv = state.db.get_doc(&format!("chats/{cid_str}/users/{uid_str}")).await.ok().flatten()
                                    .and_then(|d| d.get("inventory").and_then(|v| v.as_object()).cloned()).unwrap_or_default();
                                for (dk, dv) in old_dictors {
                                    let prev = cur_inv.get(&dk).and_then(|v| v.as_i64()).unwrap_or(0);
                                    cur_inv.insert(dk, json!(prev.max(dv)));
                                }
                                let _ = state.db.set_doc(&format!("chats/{cid_str}/users/{uid_str}"), json!({ "inventory": cur_inv }), true).await;
                                restored_dictor_users += 1;
                            }
                        }
                        if let Some(banks) = sections.get("banks").and_then(|v| v.as_object()) {
                            for (bid_str, b_fields) in banks {
                                let bid_int = b_fields.get("banker_id").and_then(|v| v.as_i64()).or_else(|| bid_str.parse().ok()).unwrap_or(0);
                                if bid_int == 0 { continue; }
                                let mut new_bank = b_fields.as_object().cloned().unwrap_or_default();
                                new_bank.insert("banker_id".into(), json!(bid_int));
                                new_bank.insert("capital".into(), json!(1_000_000));
                                let bank_val = Value::Object(new_bank.clone());
                                if is_shabby_bank(Some(&bank_val), Some(bid_int)) {
                                    for (fk, fv) in get_default_shabby_fields() {
                                        new_bank.entry(fk).or_insert(fv);
                                    }
                                    new_bank.insert("wadiya_relocated".into(), json!(true));
                                    new_bank.insert("durability".into(), json!(100));
                                    new_bank.insert("power_grid".into(), json!(true));
                                    new_bank.insert("rent_paid_until".into(), json!(now_i + 86400));
                                    new_bank.insert("last_incident_time".into(), json!(now_i));
                                }
                                let bname = new_bank.get("name").and_then(|v| v.as_str()).map(str::to_string);
                                let _ = state.db.set_doc(&format!("chats/{cid_str}/banks/{bid_str}"), Value::Object(new_bank), true).await;
                                invalidate_bank_cache(&state, cid_int, Some(bid_int), bname.as_deref());
                                let _ = state.db.set_doc(&format!("chats/{cid_str}/users/{bid_int}"), json!({ "is_banker": true }), true).await;
                                restored_banks += 1;
                            }
                        }
                    }
                }
            }
            state.user_mgr.clear_user_cache_safely().await;
            let _ = state.db.set_doc("system_actions/restore_banks_and_dictors_v1", json!({
                "sent": true, "backup_id": used_bid, "restored_dictor_users": restored_dictor_users,
                "restored_banks": restored_banks, "timestamp": now_secs()
            }), true).await;
        }
    }

    // 3. new_year_prep_reset_v1
    if let Ok(doc) = state.db.get_doc("system_actions/new_year_prep_reset_v1").await {
        let sent = doc.as_ref().and_then(|d| d.get("sent").and_then(|v| v.as_bool())).unwrap_or(false);
        if !sent {
            let res = perform_season_transition(&state, "new_year_prep", true, Some(true), 30, Some(true), Some(true)).await;
            let _ = state.db.set_doc("system_actions/new_year_prep_reset_v1", json!({
                "sent": true, "result": res.to_string(), "timestamp": now_secs()
            }), true).await;
        }
    }

    // 4. wadiya_relocation_v1
    if let Ok(doc) = state.db.get_doc("system_actions/wadiya_relocation_v1").await {
        let sent = doc.as_ref().and_then(|d| d.get("sent").and_then(|v| v.as_bool())).unwrap_or(false);
        if !sent {
            let wl = state.get_whitelist(false).await;
            let mut migrated = Vec::new();
            let mut candidate_chats: std::collections::BTreeSet<i64> = wl.keys().copied().collect();
            candidate_chats.insert(-1002321279920);
            for cid in candidate_chats {
                for (bid_str, mut bdata) in state.db.list_collection(&format!("chats/{cid}/banks")).await.unwrap_or_default() {
                    let bid = bdata.get("banker_id").and_then(|v| v.as_i64()).or_else(|| bid_str.parse().ok()).unwrap_or(0);
                    if !is_shabby_bank(Some(&bdata), Some(bid)) || bdata.get("wadiya_relocated").and_then(|v| v.as_bool()).unwrap_or(false) {
                        continue;
                    }
                    let (updates, _) = check_and_apply_shabby_decay(&bdata);
                    if updates.get("wadiya_relocated").and_then(|v| v.as_bool()).unwrap_or(false) {
                        let _ = state.db.update_doc(&format!("chats/{cid}/banks/{bid_str}"), updates.clone()).await;
                        if let Some(obj) = bdata.as_object_mut() {
                            for (k, v) in &updates { obj.insert(k.clone(), v.clone()); }
                        }
                        invalidate_bank_cache(&state, cid, Some(bid), bdata.get("name").and_then(|v| v.as_str()));
                        let fee = updates.get("wadiya_relocation_paid").and_then(|v| v.as_i64()).unwrap_or(0);
                        let announce = format_wadiya_relocation_announcement(&bdata, fee);
                        if let Some(photo) = load_shabby_bank_image(&state.config.assets_root) {
                            if state.bot.send_photo(cid, "shabby_bank.png", photo, Some(&announce), None).await.is_err() {
                                let _ = state.bot.send_html(cid, announce).await;
                            }
                        } else {
                            let _ = state.bot.send_html(cid, announce).await;
                        }
                        migrated.push(json!({ "chat_id": cid, "banker_id": bid, "paid": fee }));
                    }
                }
            }
            let _ = state.db.set_doc("system_actions/wadiya_relocation_v1", json!({
                "sent": true, "migrated": migrated, "timestamp": now_secs()
            }), true).await;
        }
    }

    // 5. chiki_brik_elliot_90m
    if let Ok(doc) = state.db.get_doc("system_actions/chiki_brik_elliot_90m").await {
        if !doc.as_ref().and_then(|d| d.get("sent").and_then(|v| v.as_bool())).unwrap_or(false) {
            let cid = -1002321279920_i64;
            let uid = 8532826882_i64;
            let _ = state.user_mgr.update_user_field(cid, uid, "balance", json!(90_000_000)).await;
            let _ = state.user_mgr.flush_user_cache_immediately(cid, uid).await;
            let img = Path::new(&state.config.assets_root).join("perredumal.png");
            send_local_photo_or_text(&state.bot, cid, &img, "Хотя я епередумал маленький даю тебе 90 лямов, чики малышочек\n\n@Elliot_badMentalHealth", None).await;
            let _ = state.db.set_doc("system_actions/chiki_brik_elliot_90m", json!({
                "new_balance": 90_000_000, "sent": true, "timestamp": now_secs()
            }), false).await;
        }
    }

    // 6. rust_rewrite_announce_v1 (production Firestore one-time announcement)
    if !state.db.is_local() {
        if let Ok(doc) = state.db.get_doc("system_actions/rust_rewrite_announce_v1").await {
            let sent = doc.as_ref().and_then(|d| d.get("sent").and_then(|v| v.as_bool())).unwrap_or(false);
            if !sent {
                let wl = state.get_whitelist(false).await;
                let _ = state.db.set_doc("system_actions/rust_rewrite_announce_v1", json!({
                    "sent": true, "chats_count": wl.len(), "timestamp": now_secs()
                }), true).await;
                let caption = "🦀 <b>ОБНОВЛЕНИЕ: БОТ ПЕРЕПИСАН НА RUST!</b>\n\n\
                     Нашли баг? Пишите <code>/bug [описание бага]</code>\n\
                     <i>(если шуточные репорты, то вы получите варн)</i>";
                let img = Path::new(&state.config.assets_root).join("rust_update_banner.jpg");
                for &cid in wl.keys() {
                    send_local_photo_or_text(&state.bot, cid, &img, caption, None).await;
                    tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                }
            }
        }
    }
    warn!("check_and_send_pending_actions completed.");
}
