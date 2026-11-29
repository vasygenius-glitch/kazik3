use std::time::Duration;

use bytes::Bytes;
use reqwest::multipart;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use thiserror::Error;
use tracing::warn;

use crate::types::{
    ApiResponse, BotCommand, Chat, ChatMember, ChatPermissions, InlineKeyboardMarkup, MenuButton,
    Message, Update, User,
};

#[derive(Debug, Error)]
pub enum TgError {
    #[error("Telegram API error {code}: {description}")]
    Api {
        code: i64,
        description: String,
        retry_after: Option<u64>,
    },
    #[error("HTTP error calling Telegram API: {0}")]
    Http(String),
    #[error("Decode error from Telegram API: {0}")]
    Decode(String),
}

impl TgError {
    pub fn is_bad_request(&self) -> bool {
        matches!(self, TgError::Api { code: 400, .. })
    }

    pub fn is_forbidden(&self) -> bool {
        matches!(self, TgError::Api { code: 403, .. })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SendMessageParams {
    pub chat_id: i64,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parse_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to_message_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_markup: Option<InlineKeyboardMarkup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disable_web_page_preview: Option<bool>,
}

impl SendMessageParams {
    pub fn new(chat_id: i64, text: impl Into<String>) -> Self {
        Self {
            chat_id,
            text: text.into(),
            parse_mode: Some("HTML".to_string()),
            reply_to_message_id: None,
            reply_markup: None,
            disable_web_page_preview: None,
        }
    }

    pub fn reply_to(mut self, message_id: i64) -> Self {
        self.reply_to_message_id = Some(message_id);
        self
    }

    pub fn markup(mut self, markup: Option<InlineKeyboardMarkup>) -> Self {
        self.reply_markup = markup;
        self
    }

    pub fn disable_preview(mut self, disable: bool) -> Self {
        self.disable_web_page_preview = Some(disable);
        self
    }

    pub fn parse_mode(mut self, mode: Option<&str>) -> Self {
        self.parse_mode = mode.map(str::to_string);
        self
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EditMessageTextParams {
    pub chat_id: i64,
    pub message_id: i64,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parse_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_markup: Option<InlineKeyboardMarkup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disable_web_page_preview: Option<bool>,
}

impl EditMessageTextParams {
    pub fn new(chat_id: i64, message_id: i64, text: impl Into<String>) -> Self {
        Self {
            chat_id,
            message_id,
            text: text.into(),
            parse_mode: Some("HTML".to_string()),
            reply_markup: None,
            disable_web_page_preview: None,
        }
    }

    pub fn markup(mut self, markup: Option<InlineKeyboardMarkup>) -> Self {
        self.reply_markup = markup;
        self
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EditMessageCaptionParams {
    pub chat_id: i64,
    pub message_id: i64,
    pub caption: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parse_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_markup: Option<InlineKeyboardMarkup>,
}

impl EditMessageCaptionParams {
    pub fn new(chat_id: i64, message_id: i64, caption: impl Into<String>) -> Self {
        Self {
            chat_id,
            message_id,
            caption: caption.into(),
            parse_mode: Some("HTML".to_string()),
            reply_markup: None,
        }
    }

    pub fn markup(mut self, markup: Option<InlineKeyboardMarkup>) -> Self {
        self.reply_markup = markup;
        self
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EditMessageReplyMarkupParams {
    pub chat_id: i64,
    pub message_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_markup: Option<InlineKeyboardMarkup>,
}

#[derive(Clone)]
pub struct BotClient {
    http: reqwest::Client,
    token: String,
    base_url: String,
}

impl BotClient {
    pub fn new(
        token: impl Into<String>,
        base_url: impl Into<String>,
        timeout: Duration,
    ) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .build()?;
        let base = base_url.into().trim().trim_end_matches('/').to_string();
        Ok(Self {
            http,
            token: token.into(),
            base_url: base,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Connect using custom TELEGRAM_API_URL (if non-empty) then fallback to api.telegram.org.
    pub async fn connect_with_fallback(
        token: &str,
        custom_api_url: Option<&str>,
        request_timeout: Duration,
        connect_timeout: Duration,
        retry_delay: Duration,
    ) -> anyhow::Result<(Self, User)> {
        if token.trim().is_empty() {
            anyhow::bail!("BOT_TOKEN не задан. Настройте окружение перед запуском.");
        }

        let mut candidates: Vec<(&str, String)> = Vec::new();
        if let Some(custom) = custom_api_url {
            let trimmed = custom.trim().trim_end_matches('/');
            if !trimmed.is_empty() {
                candidates.push(("custom", trimmed.to_string()));
            }
        }
        candidates.push(("telegram", "https://api.telegram.org".to_string()));

        for (name, base) in candidates {
            for attempt in 1..=2 {
                let client = Self::new(token, &base, request_timeout)?;
                match tokio::time::timeout(connect_timeout, client.get_me()).await {
                    Ok(Ok(me)) => return Ok((client, me)),
                    Ok(Err(e)) => {
                        warn!(
                            "Telegram connection {} attempt {}/2 failed: {}",
                            name, attempt, e
                        );
                    }
                    Err(_) => {
                        warn!(
                            "Telegram connection {} attempt {}/2 timed out",
                            name, attempt
                        );
                    }
                }
                if attempt < 2 {
                    tokio::time::sleep(retry_delay).await;
                }
            }
        }

        anyhow::bail!("Нет подключения к Telegram. Проверьте токен, сеть и TELEGRAM_API_URL.")
    }

    pub fn bot_id(&self) -> i64 {
        self.token
            .split(':')
            .next()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0)
    }

    fn redact(&self, text: &str) -> String {
        if self.token.is_empty() {
            text.to_string()
        } else {
            text.replace(&self.token, "***")
        }
    }

    fn endpoint(&self, method: &str) -> String {
        format!("{}/bot{}/{}", self.base_url, self.token, method)
    }

    async fn call_json<P: Serialize + ?Sized, R: DeserializeOwned>(
        &self,
        method: &str,
        params: &P,
    ) -> Result<R, TgError> {
        let url = self.endpoint(method);
        let max_attempts = if method == "getUpdates" { 1 } else { 3 };
        let mut last_err: Option<TgError> = None;

        for attempt in 0..max_attempts {
            let resp = match self.http.post(&url).json(params).send().await {
                Ok(r) => r,
                Err(e) => {
                    let err = TgError::Http(self.redact(&e.to_string()));
                    if attempt + 1 < max_attempts {
                        tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
                        last_err = Some(err);
                        continue;
                    }
                    return Err(err);
                }
            };

            let status = resp.status();
            let text = resp
                .text()
                .await
                .map_err(|e| TgError::Http(self.redact(&e.to_string())))?;

            let parsed: ApiResponse<R> = serde_json::from_str(&text).map_err(|e| {
                TgError::Decode(format!(
                    "{method} (HTTP {}): {} — body: {}",
                    status,
                    e,
                    self.redact(&text.chars().take(200).collect::<String>())
                ))
            })?;

            if parsed.ok {
                if let Some(res) = parsed.result {
                    return Ok(res);
                }
                return Err(TgError::Decode(format!(
                    "{method}: ok=true but result is null"
                )));
            }

            let code = parsed.error_code.unwrap_or(status.as_u16() as i64);
            let description = parsed
                .description
                .unwrap_or_else(|| "Unknown Telegram API error".to_string());
            let retry_after = parsed.parameters.and_then(|p| p.retry_after);

            let err = TgError::Api {
                code,
                description: self.redact(&description),
                retry_after,
            };

            if code == 429 && attempt + 1 < max_attempts {
                let wait = retry_after.unwrap_or(1).clamp(1, 30);
                warn!("Telegram 429 on {}; sleeping {}s", method, wait);
                tokio::time::sleep(Duration::from_secs(wait)).await;
                last_err = Some(err);
                continue;
            }
            if code >= 500 && attempt + 1 < max_attempts {
                tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                last_err = Some(err);
                continue;
            }
            if method != "getUpdates"
                && !description.contains("message is not modified")
                && !description.contains("query is too old")
            {
                warn!("Telegram API {} failed: {}", method, err);
            }
            return Err(err);
        }

        Err(last_err.unwrap_or_else(|| TgError::Http("exhausted retries".to_string())))
    }

    pub async fn get_me(&self) -> Result<User, TgError> {
        self.call_json("getMe", &json!({})).await
    }

    pub async fn delete_webhook(&self, drop_pending_updates: bool) -> Result<bool, TgError> {
        self.call_json(
            "deleteWebhook",
            &json!({ "drop_pending_updates": drop_pending_updates }),
        )
        .await
    }

    pub async fn get_updates(
        &self,
        offset: i64,
        timeout_secs: u64,
        allowed_updates: &[&str],
    ) -> Result<Vec<Update>, TgError> {
        self.call_json(
            "getUpdates",
            &json!({
                "offset": offset,
                "timeout": timeout_secs,
                "allowed_updates": allowed_updates,
            }),
        )
        .await
    }

    pub async fn send_message(&self, params: SendMessageParams) -> Result<Message, TgError> {
        self.call_json("sendMessage", &params).await
    }

    pub async fn send_html(
        &self,
        chat_id: i64,
        text: impl Into<String>,
    ) -> Result<Message, TgError> {
        self.send_message(SendMessageParams::new(chat_id, text)).await
    }

    pub async fn edit_message_text(
        &self,
        params: EditMessageTextParams,
    ) -> Result<Value, TgError> {
        self.call_json("editMessageText", &params).await
    }

    pub async fn edit_message_caption(
        &self,
        params: EditMessageCaptionParams,
    ) -> Result<Value, TgError> {
        self.call_json("editMessageCaption", &params).await
    }

    pub async fn edit_message_reply_markup(
        &self,
        params: EditMessageReplyMarkupParams,
    ) -> Result<Value, TgError> {
        self.call_json("editMessageReplyMarkup", &params).await
    }

    pub async fn delete_message(&self, chat_id: i64, message_id: i64) -> Result<bool, TgError> {
        self.call_json(
            "deleteMessage",
            &json!({ "chat_id": chat_id, "message_id": message_id }),
        )
        .await
    }

    pub async fn answer_callback_query(
        &self,
        callback_query_id: &str,
        text: Option<&str>,
        show_alert: bool,
    ) -> Result<bool, TgError> {
        let mut body = json!({
            "callback_query_id": callback_query_id,
            "show_alert": show_alert,
        });
        if let Some(t) = text {
            body["text"] = json!(t);
        }
        self.call_json("answerCallbackQuery", &body).await
    }

    pub async fn send_photo(
        &self,
        chat_id: i64,
        filename: &str,
        bytes: Bytes,
        caption: Option<&str>,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TgError> {
        self.send_media("sendPhoto", "photo", chat_id, filename, bytes, caption, reply_markup)
            .await
    }

    pub async fn send_voice(
        &self,
        chat_id: i64,
        filename: &str,
        bytes: Bytes,
        caption: Option<&str>,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TgError> {
        self.send_media("sendVoice", "voice", chat_id, filename, bytes, caption, reply_markup)
            .await
    }

    pub async fn send_dice(&self, chat_id: i64, emoji: &str) -> Result<Message, TgError> {
        self.call_json("sendDice", &json!({ "chat_id": chat_id, "emoji": emoji }))
            .await
    }

    pub async fn edit_message_media_photo(
        &self,
        chat_id: i64,
        message_id: i64,
        filename: &str,
        bytes: Bytes,
        caption: Option<&str>,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Value, TgError> {
        let url = self.endpoint("editMessageMedia");
        let mut media_obj = json!({
            "type": "photo",
            "media": "attach://photo_file",
            "parse_mode": "HTML",
        });
        if let Some(c) = caption {
            media_obj["caption"] = json!(c);
        }
        let part = multipart::Part::bytes(bytes.to_vec()).file_name(filename.to_string());
        let mut form = multipart::Form::new()
            .text("chat_id", chat_id.to_string())
            .text("message_id", message_id.to_string())
            .text("media", media_obj.to_string())
            .part("photo_file", part);
        if let Some(rm) = reply_markup {
            let rm_json =
                serde_json::to_string(rm).map_err(|e| TgError::Decode(e.to_string()))?;
            form = form.text("reply_markup", rm_json);
        }

        let resp = self
            .http
            .post(&url)
            .multipart(form)
            .send()
            .await
            .map_err(|e| TgError::Http(self.redact(&e.to_string())))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TgError::Http(self.redact(&e.to_string())))?;
        let parsed: ApiResponse<Value> = serde_json::from_str(&text)
            .map_err(|e| TgError::Decode(format!("editMessageMedia ({status}): {e}")))?;
        if parsed.ok {
            parsed
                .result
                .ok_or_else(|| TgError::Decode("editMessageMedia: null result".to_string()))
        } else {
            Err(TgError::Api {
                code: parsed.error_code.unwrap_or(status.as_u16() as i64),
                description: self.redact(&parsed.description.unwrap_or_default()),
                retry_after: parsed.parameters.and_then(|p| p.retry_after),
            })
        }
    }

    async fn send_media(
        &self,
        method: &str,
        field: &str,
        chat_id: i64,
        filename: &str,
        bytes: Bytes,
        caption: Option<&str>,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TgError> {
        let url = self.endpoint(method);
        let part = multipart::Part::bytes(bytes.to_vec()).file_name(filename.to_string());
        let mut form = multipart::Form::new()
            .text("chat_id", chat_id.to_string())
            .text("parse_mode", "HTML")
            .part(field.to_string(), part);
        if let Some(c) = caption {
            form = form.text("caption", c.to_string());
        }
        if let Some(rm) = reply_markup {
            let rm_json = serde_json::to_string(rm)
                .map_err(|e| TgError::Decode(e.to_string()))?;
            form = form.text("reply_markup", rm_json);
        }

        let resp = self
            .http
            .post(&url)
            .multipart(form)
            .send()
            .await
            .map_err(|e| TgError::Http(self.redact(&e.to_string())))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| TgError::Http(self.redact(&e.to_string())))?;
        let parsed: ApiResponse<Message> = serde_json::from_str(&text)
            .map_err(|e| TgError::Decode(format!("{method} ({status}): {e}")))?;
        if parsed.ok {
            parsed
                .result
                .ok_or_else(|| TgError::Decode(format!("{method}: null result")))
        } else {
            Err(TgError::Api {
                code: parsed.error_code.unwrap_or(status.as_u16() as i64),
                description: self.redact(&parsed.description.unwrap_or_default()),
                retry_after: parsed.parameters.and_then(|p| p.retry_after),
            })
        }
    }

    pub async fn get_chat(&self, chat_id: i64) -> Result<Chat, TgError> {
        self.call_json("getChat", &json!({ "chat_id": chat_id })).await
    }

    pub async fn get_chat_member(
        &self,
        chat_id: i64,
        user_id: i64,
    ) -> Result<ChatMember, TgError> {
        self.call_json(
            "getChatMember",
            &json!({ "chat_id": chat_id, "user_id": user_id }),
        )
        .await
    }

    pub async fn get_chat_administrators(&self, chat_id: i64) -> Result<Vec<ChatMember>, TgError> {
        self.call_json("getChatAdministrators", &json!({ "chat_id": chat_id }))
            .await
    }

    pub async fn restrict_chat_member(
        &self,
        chat_id: i64,
        user_id: i64,
        permissions: ChatPermissions,
        until_date: Option<i64>,
    ) -> Result<bool, TgError> {
        let mut body = json!({
            "chat_id": chat_id,
            "user_id": user_id,
            "permissions": permissions,
        });
        if let Some(ts) = until_date {
            body["until_date"] = json!(ts);
        }
        self.call_json("restrictChatMember", &body).await
    }

    pub async fn set_my_commands(&self, commands: &[BotCommand]) -> Result<bool, TgError> {
        self.call_json("setMyCommands", &json!({ "commands": commands }))
            .await
    }

    pub async fn set_chat_menu_button(&self, menu_button: MenuButton) -> Result<bool, TgError> {
        self.call_json("setChatMenuButton", &json!({ "menu_button": menu_button }))
            .await
    }

    pub async fn ban_chat_member(
        &self,
        chat_id: i64,
        user_id: i64,
        until_date: Option<i64>,
    ) -> Result<bool, TgError> {
        let mut body = json!({ "chat_id": chat_id, "user_id": user_id });
        if let Some(ts) = until_date {
            body["until_date"] = json!(ts);
        }
        self.call_json("banChatMember", &body).await
    }

    pub async fn unban_chat_member(
        &self,
        chat_id: i64,
        user_id: i64,
        only_if_banned: bool,
    ) -> Result<bool, TgError> {
        self.call_json(
            "unbanChatMember",
            &json!({ "chat_id": chat_id, "user_id": user_id, "only_if_banned": only_if_banned }),
        )
        .await
    }

    pub async fn export_chat_invite_link(&self, chat_id: i64) -> Result<String, TgError> {
        self.call_json("exportChatInviteLink", &json!({ "chat_id": chat_id }))
            .await
    }

    pub async fn forward_message(
        &self,
        chat_id: i64,
        from_chat_id: i64,
        message_id: i64,
    ) -> Result<Message, TgError> {
        self.call_json(
            "forwardMessage",
            &json!({
                "chat_id": chat_id,
                "from_chat_id": from_chat_id,
                "message_id": message_id
            }),
        )
        .await
    }

    pub async fn copy_message(
        &self,
        chat_id: i64,
        from_chat_id: i64,
        message_id: i64,
    ) -> Result<Value, TgError> {
        self.call_json(
            "copyMessage",
            &json!({
                "chat_id": chat_id,
                "from_chat_id": from_chat_id,
                "message_id": message_id
            }),
        )
        .await
    }

    pub async fn send_photo_url(
        &self,
        chat_id: i64,
        photo_url: &str,
        caption: Option<&str>,
        reply_markup: Option<&InlineKeyboardMarkup>,
    ) -> Result<Message, TgError> {
        let mut body = json!({
            "chat_id": chat_id,
            "photo": photo_url,
            "parse_mode": "HTML",
        });
        if let Some(c) = caption {
            body["caption"] = json!(c);
        }
        if let Some(rm) = reply_markup {
            body["reply_markup"] = serde_json::to_value(rm)
                .map_err(|e| TgError::Decode(e.to_string()))?;
        }
        self.call_json("sendPhoto", &body).await
    }
}
