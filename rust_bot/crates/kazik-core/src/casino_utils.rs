use dashmap::DashSet;
use kazik_tg::{BotClient, CallbackQuery, InlineKeyboardBuilder, Message, SendMessageParams};

pub struct ConfirmLockStore {
    locks: DashSet<(i64, i64)>,
}

impl ConfirmLockStore {
    pub fn new() -> Self {
        Self {
            locks: DashSet::new(),
        }
    }

    pub fn try_acquire(&self, chat_id: i64, message_id: i64) -> bool {
        self.locks.insert((chat_id, message_id))
    }

    pub fn release(&self, chat_id: i64, message_id: i64) {
        self.locks.remove(&(chat_id, message_id));
    }
}

impl Default for ConfirmLockStore {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn ask_casino_confirmation(
    bot: &BotClient,
    message: &Message,
    game_name: &str,
    bet: i64,
    extra: Option<&str>,
) {
    let Some(user) = &message.from else { return };
    let mut cb_data = format!("cas_conf_{}_{}_{}", game_name, bet, user.id);
    if let Some(ex) = extra {
        cb_data.push('_');
        cb_data.push_str(ex);
    }

    let markup = InlineKeyboardBuilder::new()
        .button("✅ Подтвердить ставку", cb_data)
        .button("❌ Отмена", format!("cas_cancel_{}", user.id))
        .adjust(1)
        .as_markup();

    let text = format!(
        "🎰 <b>ПОДТВЕРЖДЕНИЕ СТАВКИ</b>\n\n\
         Игра: <b>{}</b>\n\
         Ставка: <b>{}</b> сыр.\n\n\
         <i>Вы уверены, что хотите сделать ставку?</i>",
        game_name.to_uppercase(),
        bet
    );
    let _ = bot
        .send_message(SendMessageParams::new(message.chat.id, text).markup(Some(markup)))
        .await;
}

pub async fn handle_cas_cancel(bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let parts: Vec<&str> = data.split('_').collect();
    if parts.len() > 2 {
        if let Ok(owner_id) = parts[2].parse::<i64>() {
            if cb.from.id != owner_id {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("⛔ Это не ваша игра!"), true)
                    .await;
                return;
            }
        }
    }
    let _ = bot
        .answer_callback_query(&cb.id, Some("Ставка отменена."), false)
        .await;
    if let Some(msg) = &cb.message {
        let _ = bot.delete_message(msg.chat.id, msg.message_id).await;
    }
}
