use kazik_tg::{Message, SendMessageParams};

use crate::escape::escape_html;
use crate::state::AppState;
use crate::v2::security::parse_chat_token;

const INTRO: &str = "🍄 <b>Казик V2</b> — казино сыроежек прямо внутри Telegram\n\n\
🃏 Блэкджек, слоты, кости, напёрстки, «Тихая охота», баккара, видео-покер и КНБ против ИИ\n\
👥 Общие столы чата: Краш, Рулетка, Складчина и Дуэли — видно, кто играет прямо сейчас\n\
🏆 Лига недели с призовым фондом, задания дня, кешбэк, уровни и достижения\n\
🎁 Бонус, работа и «дело» — как в командах, только с анимациями\n\n\
Шансы честные: казино оставляет себе ~3%. Баланс общий с ботом этого чата.";

const HELP: &str = "<b>Казик V2</b>\n/v2 — открыть приложение\n/v2 on · /v2 off — включить или выключить в этом чате\n\
/v2 announce on|off — анонсы крупных выигрышей\n/v2 status — состояние и настройка";

async fn open_group(state: &AppState, message: &Message, prefix: &str) {
    let chat_id = message.chat.id;
    let markup = state
        .v2_links
        .open_markup(&state.config, chat_id, "🍄 Открыть Казик");
    let mut text = if prefix.is_empty() {
        INTRO.to_string()
    } else {
        format!("{prefix}\n\n{INTRO}")
    };
    if markup.is_none() {
        text.push_str("\n\n⚠️ Ссылка на приложение пока не настроена — создателю: /v2 status.");
    } else if state.v2_links.direct_link(&state.config, chat_id).is_none() {
        text.push_str("\n\n<i>Кнопка откроет личку с ботом — там нажми «Открыть Казик».</i>");
    }
    let _ = state
        .bot
        .send_message(
            SendMessageParams::new(chat_id, text)
                .markup(markup)
                .disable_preview(true),
        )
        .await;
}

async fn send_status(state: &AppState, message: &Message) {
    let chat_id = message.chat.id;
    let on = state.v2_settings.enabled(&state.db, chat_id).await;
    let announce = state.v2_settings.announce_enabled(&state.db, chat_id).await;
    let url = state.v2_links.webapp_url(&state.config);
    let url_display = if url.is_empty() {
        "не задан (V2_WEBAPP_URL / SPACE_HOST)".to_string()
    } else {
        url
    };
    let mode = if !state.config.v2_app_short_name.is_empty() {
        format!(
            "Mini App «{}» — открывается прямо в группе",
            escape_html(&state.config.v2_app_short_name)
        )
    } else if state.v2_links.is_main_app() {
        "Main Mini App — открывается прямо в группе".to_string()
    } else {
        "через личку с ботом (настрой Main Mini App в @BotFather, чтобы открывать прямо в группе)"
            .to_string()
    };

    let text = format!(
        "🍄 <b>Казик V2 в этом чате:</b> {}\n\
         📣 Анонсы выигрышей: {}\n\
         🌐 Адрес приложения: <code>{}</code>\n\
         🔗 Открытие: {}\n\nДругие чаты не затрагиваются: включение действует только здесь.",
        if on { "включён ✅" } else { "выключен ⛔️" },
        if announce { "вкл" } else { "выкл" },
        escape_html(&url_display),
        mode
    );
    let _ = state
        .bot
        .send_message(SendMessageParams::new(chat_id, text).disable_preview(true))
        .await;
}

async fn send_webapp(state: &AppState, message: &Message, chat_id: i64, title: &str) {
    if !state.v2_settings.enabled(&state.db, chat_id).await {
        let _ = state
            .bot
            .send_html(
                message.chat.id,
                "В этом чате Казик V2 выключен. Включить: /v2 on (в группе).",
            )
            .await;
        return;
    }
    let Some(markup) = state
        .v2_links
        .webapp_markup(&state.config, chat_id, "🍄 Открыть Казик")
    else {
        let _ = state
            .bot
            .send_html(
                message.chat.id,
                "Адрес приложения не настроен. Создателю: задай V2_WEBAPP_URL.",
            )
            .await;
        return;
    };
    let where_str = if title.is_empty() {
        String::new()
    } else {
        format!(" чата «{}»", escape_html(title))
    };
    let _ = state
        .bot
        .send_message(
            SendMessageParams::new(
                message.chat.id,
                format!("🍄 Казик{where_str} готов. Жми кнопку — откроется приложение."),
            )
            .markup(Some(markup)),
        )
        .await;
}

async fn fetch_chat_title(state: &AppState, chat_id: i64) -> String {
    match state.bot.get_chat(chat_id).await {
        Ok(c) => c.title.unwrap_or_default(),
        Err(_) => String::new(),
    }
}

pub async fn cmd_v2(state: &AppState, message: &Message, raw_args: &str) {
    let Some(user) = &message.from else { return };
    if user.is_bot {
        return;
    }
    if message.chat.is_private() {
        let primary = state.user_mgr.load_user_primary_chat(user.id).await;
        let Some(cid) = primary.filter(|&c| c < 0) else {
            let _ = state
                .bot
                .send_html(
                    message.chat.id,
                    "Сначала напиши /v2 в своей группе — Казик привязан к чату.",
                )
                .await;
            return;
        };
        let title = fetch_chat_title(state, cid).await;
        send_webapp(state, message, cid, &title).await;
        return;
    }

    let args: Vec<String> = raw_args
        .to_lowercase()
        .split_whitespace()
        .map(ToString::to_string)
        .collect();
    let chat_id = message.chat.id;
    let is_creator = state.config.creator_ids.contains(&user.id);

    if let Some(sub) = args.first().map(String::as_str) {
        if matches!(sub, "on" | "off" | "announce" | "status" | "help") {
            if sub == "help" {
                let _ = state.bot.send_html(chat_id, HELP).await;
                return;
            }
            if !is_creator {
                if sub == "status" {
                    let on = state.v2_settings.enabled(&state.db, chat_id).await;
                    let _ = state
                        .bot
                        .send_html(
                            chat_id,
                            format!(
                                "Казик V2 в этом чате {}.",
                                if on { "включён" } else { "выключен" }
                            ),
                        )
                        .await;
                } else {
                    let _ = state
                        .bot
                        .send_html(chat_id, "Переключать Казик V2 может только создатель бота.")
                        .await;
                }
                return;
            }
            if sub == "status" {
                send_status(state, message).await;
                return;
            }
            if sub == "announce" {
                let val = args
                    .get(1)
                    .is_some_and(|a| matches!(a.as_str(), "on" | "вкл" | "1"));
                let _ = state
                    .v2_settings
                    .set_announce(&state.db, chat_id, val, user.id)
                    .await;
                let _ = state
                    .bot
                    .send_html(
                        chat_id,
                        format!(
                            "📣 Анонсы крупных выигрышей {}",
                            if val { "включены." } else { "выключены." }
                        ),
                    )
                    .await;
                return;
            }

            let lock = state.v2_settings.switch_lock(chat_id);
            let _guard = lock.lock().await;
            let enable = sub == "on";
            let _ = state
                .v2_settings
                .set_enabled(&state.db, chat_id, enable, user.id)
                .await;
            if enable {
                open_group(
                    state,
                    message,
                    "✅ <b>Казик V2 включён в этом чате.</b> В других чатах ничего не изменилось.",
                )
                .await;
            } else {
                let _ = state
                    .bot
                    .send_html(
                        chat_id,
                        "⛔️ Казик V2 выключен в этом чате. Ставки на общих столах доиграются или вернутся автоматически. Старые команды работают как раньше.",
                    )
                    .await;
            }
            return;
        }
    }

    if !state.v2_settings.enabled(&state.db, chat_id).await {
        let _ = state
            .bot
            .send_html(
                chat_id,
                "Казик V2 в этом чате пока выключен.\nВключить может создатель бота: <code>/v2 on</code>",
            )
            .await;
        return;
    }
    open_group(state, message, "").await;
}

pub async fn start_v2_deeplink(state: &AppState, message: &Message, arg: &str) -> bool {
    if !message.chat.is_private() || !arg.starts_with("v2_") {
        return false;
    }
    let Some(chat_id) = parse_chat_token(&state.config.bot_token, arg) else {
        let _ = state
            .bot
            .send_html(
                message.chat.id,
                "Ссылка устарела. Напиши /v2 в группе ещё раз.",
            )
            .await;
        return true;
    };
    if chat_id > 0 {
        let _ = state
            .bot
            .send_html(
                message.chat.id,
                "Ссылка устарела. Напиши /v2 в группе ещё раз.",
            )
            .await;
        return true;
    }
    let title = fetch_chat_title(state, chat_id).await;
    send_webapp(state, message, chat_id, &title).await;
    true
}
