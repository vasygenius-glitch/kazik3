use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use kazik_tg::{BotCommand, Chat, Dice, InlineKeyboardMarkup, Message, Update, User};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{broadcast, Mutex, Notify};

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulatedUser {
    pub id: i64,
    pub first_name: String,
    #[serde(default)]
    pub last_name: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub is_bot: bool,
    pub role: String, // "creator" | "administrator" | "member"
}

impl SimulatedUser {
    pub fn to_tg_user(&self) -> User {
        User {
            id: self.id,
            is_bot: self.is_bot,
            first_name: self.first_name.clone(),
            last_name: self.last_name.clone(),
            username: self.username.clone(),
            has_main_web_app: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredMessage {
    pub message_id: i64,
    pub chat_id: i64,
    pub date: i64,
    pub from: User,
    pub text: String,
    #[serde(default)]
    pub reply_to_message_id: Option<i64>,
    #[serde(default)]
    pub reply_to_preview: Option<String>,
    #[serde(default)]
    pub reply_markup: Option<InlineKeyboardMarkup>,
    #[serde(default)]
    pub media_url: Option<String>,
    #[serde(default)]
    pub media_type: Option<String>,
    #[serde(default)]
    pub dice: Option<Dice>,
    #[serde(default)]
    pub edited: bool,
}

#[derive(Clone)]
pub struct MediaEntry {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

pub struct InnerState {
    pub chats: Vec<Chat>,
    pub users: Vec<SimulatedUser>,
    pub messages: HashMap<i64, Vec<StoredMessage>>,
    pub updates: VecDeque<Update>,
    pub commands: Vec<BotCommand>,
    pub mutes: HashMap<(i64, i64), i64>,
    pub media: HashMap<String, MediaEntry>,
}

pub struct PseudoTgState {
    pub bot_user: User,
    pub bot_token: String,
    pub next_msg_id: AtomicI64,
    pub next_update_id: AtomicI64,
    pub inner: Mutex<InnerState>,
    pub update_notify: Arc<Notify>,
    pub events_tx: broadcast::Sender<Value>,
}

impl PseudoTgState {
    pub fn new(bot_token: impl Into<String>) -> Self {
        let (events_tx, _) = broadcast::channel(512);
        let chats = vec![
            Chat {
                id: -1001234567890,
                chat_type: "supergroup".to_string(),
                title: Some("🎰 Казик Тест-Группа".to_string()),
                username: None,
                first_name: None,
                last_name: None,
                permissions: None,
            },
            Chat {
                id: -1009876543210,
                chat_type: "supergroup".to_string(),
                title: Some("💬 Вторая группа".to_string()),
                username: None,
                first_name: None,
                last_name: None,
                permissions: None,
            },
        ];

        let users = vec![
            SimulatedUser {
                id: 5416583030,
                first_name: "👑 Создатель".to_string(),
                last_name: None,
                username: Some("z_1l1".to_string()),
                is_bot: false,
                role: "creator".to_string(),
            },
            SimulatedUser {
                id: 100001,
                first_name: "🍄 Алиса".to_string(),
                last_name: None,
                username: Some("alice".to_string()),
                is_bot: false,
                role: "member".to_string(),
            },
            SimulatedUser {
                id: 100002,
                first_name: "🎲 Боб".to_string(),
                last_name: None,
                username: Some("bob".to_string()),
                is_bot: false,
                role: "member".to_string(),
            },
            SimulatedUser {
                id: 100003,
                first_name: "👮 Админ Чарли".to_string(),
                last_name: None,
                username: Some("charlie".to_string()),
                is_bot: false,
                role: "administrator".to_string(),
            },
        ];

        let bot_user = User {
            id: 999000111,
            is_bot: true,
            first_name: "Казик Rust Бот".to_string(),
            last_name: None,
            username: Some("kazik_rust_bot".to_string()),
            has_main_web_app: Some(true),
        };

        Self {
            bot_user,
            bot_token: bot_token.into(),
            next_msg_id: AtomicI64::new(1),
            next_update_id: AtomicI64::new(1),
            inner: Mutex::new(InnerState {
                chats,
                users,
                messages: HashMap::new(),
                updates: VecDeque::new(),
                commands: Vec::new(),
                mutes: HashMap::new(),
                media: HashMap::new(),
            }),
            update_notify: Arc::new(Notify::new()),
            events_tx,
        }
    }

    pub fn emit(&self, event: Value) {
        let _ = self.events_tx.send(event);
    }

    pub fn stored_to_tg_message(&self, inner: &InnerState, sm: &StoredMessage) -> Message {
        let chat = inner
            .chats
            .iter()
            .find(|c| c.id == sm.chat_id)
            .cloned()
            .unwrap_or_else(|| {
                let u = inner.users.iter().find(|u| u.id == sm.chat_id);
                Chat {
                    id: sm.chat_id,
                    chat_type: if sm.chat_id < 0 {
                        "supergroup".to_string()
                    } else {
                        "private".to_string()
                    },
                    title: if sm.chat_id < 0 {
                        Some("Тест-Группа".to_string())
                    } else {
                        None
                    },
                    username: u.and_then(|x| x.username.clone()),
                    first_name: u.map(|x| x.first_name.clone()),
                    last_name: None,
                    permissions: None,
                }
            });

        let reply_to_message = sm.reply_to_message_id.and_then(|rid| {
            inner
                .messages
                .get(&sm.chat_id)
                .and_then(|list| list.iter().find(|m| m.message_id == rid))
                .map(|orig| {
                    Box::new(Message {
                        message_id: orig.message_id,
                        date: orig.date,
                        chat: chat.clone(),
                        from: Some(orig.from.clone()),
                        sender_chat: None,
                        text: Some(orig.text.clone()),
                        caption: None,
                        reply_to_message: None,
                        reply_markup: orig.reply_markup.clone(),
                        photo: None,
                        video: None,
                        document: None,
                        voice: None,
                        audio: None,
                        dice: None,
                        forward_origin: None,
                        video_note: None,
                        sticker: None,
                        animation: None,
                        poll: None,
                        location: None,
                        contact: None,
                        new_chat_members: None,
                    })
                })
        });

        Message {
            message_id: sm.message_id,
            date: sm.date,
            chat,
            from: Some(sm.from.clone()),
            sender_chat: None,
            text: Some(sm.text.clone()),
            caption: None,
            reply_to_message,
            reply_markup: sm.reply_markup.clone(),
            photo: None,
            video: None,
            document: None,
            voice: None,
            audio: None,
            dice: sm.dice.clone(),
            forward_origin: None,
            video_note: None,
            sticker: None,
            animation: None,
            poll: None,
            location: None,
            contact: None,
            new_chat_members: None,
        }
    }

    pub async fn push_user_message(
        &self,
        chat_id: i64,
        user_id: i64,
        text: String,
        reply_to_message_id: Option<i64>,
    ) -> StoredMessage {
        let mut inner = self.inner.lock().await;
        let user = inner
            .users
            .iter()
            .find(|u| u.id == user_id)
            .map(SimulatedUser::to_tg_user)
            .unwrap_or_else(|| User {
                id: user_id,
                is_bot: false,
                first_name: format!("Игрок {user_id}"),
                last_name: None,
                username: None,
                has_main_web_app: None,
            });

        let reply_preview = reply_to_message_id.and_then(|rid| {
            inner
                .messages
                .get(&chat_id)
                .and_then(|list| list.iter().find(|m| m.message_id == rid))
                .map(|m| {
                    let snippet: String = m.text.chars().take(60).collect();
                    format!("{}: {}", m.from.first_name, snippet)
                })
        });

        let msg_id = self.next_msg_id.fetch_add(1, Ordering::SeqCst);
        let sm = StoredMessage {
            message_id: msg_id,
            chat_id,
            date: now_unix(),
            from: user,
            text,
            reply_to_message_id,
            reply_to_preview: reply_preview,
            reply_markup: None,
            media_url: None,
            media_type: None,
            dice: None,
            edited: false,
        };
        inner
            .messages
            .entry(chat_id)
            .or_default()
            .push(sm.clone());

        let tg_msg = self.stored_to_tg_message(&inner, &sm);
        let upd_id = self.next_update_id.fetch_add(1, Ordering::SeqCst);
        inner.updates.push_back(Update {
            update_id: upd_id,
            message: Some(tg_msg),
            callback_query: None,
        });
        drop(inner);

        self.emit(json!({ "type": "message_new", "message": sm }));
        self.update_notify.notify_waiters();
        sm
    }

    pub async fn push_callback(&self, chat_id: i64, user_id: i64, message_id: i64, data: String) {
        let mut inner = self.inner.lock().await;
        let user = inner
            .users
            .iter()
            .find(|u| u.id == user_id)
            .map(SimulatedUser::to_tg_user)
            .unwrap_or_else(|| User {
                id: user_id,
                is_bot: false,
                first_name: format!("Игрок {user_id}"),
                last_name: None,
                username: None,
                has_main_web_app: None,
            });

        let orig_msg = inner
            .messages
            .get(&chat_id)
            .and_then(|list| list.iter().find(|m| m.message_id == message_id))
            .cloned()
            .map(|sm| self.stored_to_tg_message(&inner, &sm));

        let upd_id = self.next_update_id.fetch_add(1, Ordering::SeqCst);
        let cb_id = format!("cb_{upd_id}");
        inner.updates.push_back(Update {
            update_id: upd_id,
            message: None,
            callback_query: Some(kazik_tg::CallbackQuery {
                id: cb_id,
                from: user,
                message: orig_msg,
                data: Some(data),
            }),
        });
        drop(inner);

        self.update_notify.notify_waiters();
    }
}
