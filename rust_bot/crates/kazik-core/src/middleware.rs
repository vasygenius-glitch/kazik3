use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

use kazik_db::user_manager::now_secs;
use kazik_tg::{BotClient, CallbackQuery, Message, SendMessageParams};
use serde_json::json;
use tracing::{debug, info};

use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::state::AppState;
use crate::utils::is_valid_command;

const COOLDOWN_PREFIXES: &[&str] = &["shop_", "buy_", "sell_", "inv_", "hub:"];
const TARGET_BLOCK_USERNAME: &str = "y1337o";
const BLOCK_DURATION_SECS: f64 = 9.0 * 86400.0;

pub struct MiddlewareState {
    cooldown_clicks: Mutex<VecDeque<((Option<i64>, i64), Instant)>>,
}

impl MiddlewareState {
    pub fn new() -> Self {
        Self {
            cooldown_clicks: Mutex::new(VecDeque::new()),
        }
    }

    pub fn check_cooldown(&self, chat_id: Option<i64>, user_id: i64, data: &str) -> bool {
        if !COOLDOWN_PREFIXES.iter().any(|p| data.starts_with(p)) {
            return true;
        }
        let now = Instant::now();
        let mut q = self.cooldown_clicks.lock().unwrap();
        while let Some((_, ts)) = q.front() {
            if now.duration_since(*ts).as_secs_f64() >= 0.8 {
                q.pop_front();
            } else {
                break;
            }
        }
        let key = (chat_id, user_id);
        if q.iter().any(|(k, _)| *k == key) {
            return false;
        }
        q.push_back((key, now));
        if q.len() > 10_000 {
            q.pop_front();
        }
        true
    }
}

impl Default for MiddlewareState {
    fn default() -> Self {
        Self::new()
    }
}

async fn is_y1337o_blocked(state: &AppState, user: &kazik_tg::User) -> bool {
    let uname = user
        .username
        .as_deref()
        .unwrap_or("")
        .trim_start_matches('@')
        .to_lowercase();
    let uid = user.id;

    let mut st = state.y1337o_lock.lock().await;
    let is_target = uname == TARGET_BLOCK_USERNAME || st.user_id == Some(uid);
    if !is_target {
        return false;
    }

    if !st.loaded {
        if let Ok(Some(doc)) = state.db.get_doc("system_actions/y1337o_accounts_block").await {
            st.blocked_until = doc.get("blocked_until").and_then(|v| v.as_f64());
            st.user_id = doc.get("user_id").and_then(|v| v.as_i64());
        }
        if st.blocked_until.is_none() {
            let until = now_secs() + BLOCK_DURATION_SECS;
            st.blocked_until = Some(until);
            let db = state.db.clone();
            tokio::spawn(async move {
                let _ = db
                    .set_doc(
                        "system_actions/y1337o_accounts_block",
                        json!({
                            "username": TARGET_BLOCK_USERNAME,
                            "user_id": uid,
                            "blocked_until": until
                        }),
                        true,
                    )
                    .await;
            });
        }
        st.loaded = true;
    }

    if st.user_id != Some(uid) {
        st.user_id = Some(uid);
        let db = state.db.clone();
        tokio::spawn(async move {
            let _ = db
                .set_doc(
                    "system_actions/y1337o_accounts_block",
                    json!({ "user_id": uid }),
                    true,
                )
                .await;
        });
    }

    st.blocked_until.is_some_and(|until| now_secs() < until)
}

/// Returns `true` if the message may proceed to handlers.
pub async fn run_message_middlewares(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
) -> bool {
    let text = message.content_text();
    let is_cmd = is_valid_command(text);

    if let Some(user) = &message.from {
        if is_cmd {
            let full_name = escape_html(&user.full_name());
            let uname = user
                .username
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|s| format!("@{s}"))
                .unwrap_or_default();
            let ctitle = escape_html(message.chat.title.as_deref().unwrap_or("Private"));
            crate::log_system::log_action(
                state,
                format!(
                    "💬 Команда: <b>{full_name}</b> ({}) {uname} в чате «{ctitle}» ({}): <code>{}</code>",
                    user.id,
                    message.chat.id,
                    escape_html(text)
                ),
            );
        }

        if is_cmd && is_y1337o_blocked(state, user).await {
            let _ = bot
                .send_message(
                    SendMessageParams::new(
                        message.chat.id,
                        "⛔️ <b>Вам заблокировали счета на 9 дней.</b>",
                    )
                    .reply_to(message.message_id),
                )
                .await;
            return false;
        }
    }

    if message.chat.is_group() {
        let chat_title = message.chat.title.as_deref().unwrap_or("Чат");
        if let Some(user) = &message.from {
            let log_txt = if text.is_empty() { "[Медиа/Системное]" } else { text };
            crate::log_system::log_message_to_file(
                message.chat.id,
                chat_title,
                user.id,
                &user.full_name(),
                log_txt,
            );
        }
        crate::spy::forward_spy_message(state, bot, message).await;
    }

    if !crate::handlers::group_management::check_welcome_and_moderation(state, bot, message).await
    {
        return false;
    }

    if message.chat.is_private() {
        if let Some(user) = &message.from {
            state.user_mgr.load_user_primary_chat(user.id).await;
        }
        if is_cmd {
            info!(
                "[PM] user={} text={:?}",
                message.from.as_ref().map(|u| u.id).unwrap_or(0),
                text
            );
        }
        return true;
    }

    if let Some(user) = &message.from {
        if message.chat.id < 0 {
            state.user_mgr.record_user_chat_activity(
                user.id,
                message.chat.id,
                message.chat.title.as_deref(),
            );
            let title = message.chat.title.as_deref().unwrap_or("Unknown Group");
            let wl = state.get_whitelist(false).await;
            if wl.get(&message.chat.id).map(String::as_str) != Some(title) {
                state.add_to_whitelist(message.chat.id, title).await;
            }
        }
    }

    // Whitelist enforcement if enabled
    if !state.config.disable_whitelist {
        let is_creator = message
            .from
            .as_ref()
            .is_some_and(|u| state.config.creator_ids.contains(&u.id));
        if !is_creator {
            let wl = state.get_whitelist(false).await;
            if state.is_whitelist_loaded().await && !wl.contains_key(&message.chat.id) {
                debug!("Chat {} not in whitelist", message.chat.id);
                return false;
            }
        }
    }

    // Check AIDS disease block on commands (except medical commands)
    if is_cmd {
        if let Some(user) = &message.from {
            let lower = text.trim().to_lowercase();
            let exempt = lower.starts_with("/зппп")
                || lower.starts_with("/heal")
                || lower.starts_with("/cure")
                || lower.starts_with("/start")
                || lower.starts_with("/help");
            if !exempt && user.id != state.config.creator_id {
                let name = escape_html(&user.full_name());
                if let Ok(u_data) = state
                    .user_mgr
                    .get_user_data(
                        message.chat.id,
                        user.id,
                        Some(&name),
                        user.username.as_deref(),
                    )
                    .await
                {
                    let sick = get_active_diseases(
                        &state.db,
                        &state.cache,
                        &state.user_mgr,
                        message.chat.id,
                        user.id,
                        Some(&u_data),
                    )
                    .await;
                    if sick.iter().any(|d| d == "aids") {
                        let _ = bot
                            .send_html(
                                message.chat.id,
                                "🦠 <b>СПИД:</b> Вы находитесь в реанимации. Все команды экономики и игр заблокированы! Вылечитесь через <code>/heal</code>.",
                            )
                            .await;
                        return false;
                    }
                }
            }

            // Lock system check for group commands
            if crate::lock_system::get_locked_chats(state).await.contains(&message.chat.id) {
                if let Ok(bm) = bot.get_chat_member(message.chat.id, bot.bot_id()).await {
                    if matches!(bm.status.as_str(), "administrator" | "creator") {
                        crate::lock_system::remove_lock(state, message.chat.id).await;
                        let _ = bot.send_html(
                            message.chat.id,
                            "✅ <b>Права администратора подтверждены!</b>\nВсе ресурсы разблокированы. Экономика и мини-игры снова работают в штатном режиме.",
                        ).await;
                    } else {
                        let now = now_secs();
                        let should_warn = state
                            .lock_spam_cache
                            .get(&message.chat.id)
                            .is_none_or(|t| now - *t > 60.0);
                        if should_warn {
                            state.lock_spam_cache.insert(message.chat.id, now);
                            let _ = bot.send_html(
                                message.chat.id,
                                "⚠️ <b>КРИТИЧЕСКОЕ УВЕДОМЛЕНИЕ СИСТЕМЫ</b> ⚠️\n\n\
                                 Серверные ресурсы для данной группы исчерпаны. Боту <b>необходимы права администратора</b> в этом чате.\n\n\
                                 Пожалуйста, выдайте боту права администратора, иначе бот перестанет реагировать на команды.",
                            ).await;
                        }
                        return false;
                    }
                }
            }

            info!(
                "[MSG] chat={} user={} text={:?}",
                message.chat.id, user.id, text
            );
        }
    }

    true
}

/// Returns `true` if the callback query may proceed to handlers.
pub async fn run_callback_middlewares(
    state: &AppState,
    bot: &BotClient,
    cb: &CallbackQuery,
) -> bool {
    let data = cb.data.as_deref().unwrap_or("");
    let chat_id = cb.message.as_ref().map(|m| m.chat.id);

    let full_name = escape_html(&cb.from.full_name());
    let uname = cb
        .from
        .username
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| format!("@{s}"))
        .unwrap_or_default();
    let ctitle = cb
        .message
        .as_ref()
        .and_then(|m| m.chat.title.as_deref())
        .map(escape_html)
        .unwrap_or_else(|| "Private".to_string());
    crate::log_system::log_action(
        state,
        format!(
            "🔘 Кнопка: <b>{full_name}</b> ({}) {uname} в чате «{ctitle}» ({}): <code>{}</code>",
            cb.from.id,
            chat_id.unwrap_or(0),
            escape_html(data)
        ),
    );

    if !state.middleware.check_cooldown(chat_id, cb.from.id, data) {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("⏳ Подождите немного перед следующим нажатием."),
                false,
            )
            .await;
        return false;
    }

    if is_y1337o_blocked(state, &cb.from).await {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔️ Вам заблокировали счета на 9 дней."), true)
            .await;
        return false;
    }

    if let Some(msg) = &cb.message {
        if msg.chat.is_private() {
            state.user_mgr.load_user_primary_chat(cb.from.id).await;
        } else if msg.chat.id < 0 {
            state.user_mgr.record_user_chat_activity(
                cb.from.id,
                msg.chat.id,
                msg.chat.title.as_deref(),
            );
            if crate::lock_system::get_locked_chats(state).await.contains(&msg.chat.id) {
                if let Ok(bm) = bot.get_chat_member(msg.chat.id, bot.bot_id()).await {
                    if matches!(bm.status.as_str(), "administrator" | "creator") {
                        crate::lock_system::remove_lock(state, msg.chat.id).await;
                    } else {
                        let _ = bot
                            .answer_callback_query(&cb.id, Some("⚠️ Требуются права администратора!"), true)
                            .await;
                        return false;
                    }
                }
            }
        }
    }

    info!("[CB] user={} data={:?}", cb.from.id, data);
    true
}
