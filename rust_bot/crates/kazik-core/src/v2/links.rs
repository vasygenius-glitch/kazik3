use std::sync::RwLock;

use kazik_tg::{BotClient, InlineKeyboardBuilder, InlineKeyboardMarkup};
use url::Url;

use crate::config::Config;
use crate::v2::security::chat_token;

pub struct LinkState {
    pub username: String,
    pub main_app: bool,
}

pub struct V2Links {
    state: RwLock<LinkState>,
}

impl V2Links {
    pub fn new() -> Self {
        Self {
            state: RwLock::new(LinkState {
                username: String::new(),
                main_app: false,
            }),
        }
    }

    pub async fn init(&self, bot: &BotClient) {
        if let Ok(me) = bot.get_me().await {
            let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
            g.username = me.username.unwrap_or_default();
            g.main_app = me.has_main_web_app.unwrap_or(false);
        }
    }

    pub fn is_main_app(&self) -> bool {
        self.state.read().unwrap_or_else(|e| e.into_inner()).main_app
    }

    pub fn webapp_url(&self, cfg: &Config) -> String {
        let Some(raw) = &cfg.v2_webapp_url else {
            return String::new();
        };
        let mut val = raw.trim().trim_matches(|c| c == '<' || c == '>').to_string();
        if !val.contains("://") {
            val = format!("https://{val}");
        }
        let Ok(mut parsed) = Url::parse(&val) else {
            return String::new();
        };
        let scheme = parsed.scheme();
        if scheme != "https" && scheme != "http" {
            return String::new();
        }
        // In production require https unless pointing to localhost/127.0.0.1 for local testing.
        let host = parsed.host_str().unwrap_or("");
        if scheme == "http" && host != "127.0.0.1" && host != "localhost" {
            return String::new();
        }
        let mut path = parsed.path().trim_end_matches('/').to_string();
        if !path.ends_with("/app") {
            path.push_str("/app");
        }
        path.push('/');
        parsed.set_path(&path);
        parsed.set_query(None);
        parsed.set_fragment(None);
        parsed.to_string()
    }

    pub fn direct_link(&self, cfg: &Config, chat_id: i64) -> Option<String> {
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        if g.username.is_empty() {
            return None;
        }
        let token = chat_token(&cfg.bot_token, chat_id);
        if !cfg.v2_app_short_name.is_empty() {
            return Some(format!(
                "https://t.me/{}/{}?startapp={}",
                g.username, cfg.v2_app_short_name, token
            ));
        }
        if g.main_app {
            return Some(format!(
                "https://t.me/{}?startapp={}&mode=fullscreen",
                g.username, token
            ));
        }
        None
    }

    pub fn dm_link(&self, cfg: &Config, chat_id: i64) -> Option<String> {
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        if g.username.is_empty() {
            return None;
        }
        Some(format!(
            "https://t.me/{}?start=v2_{}",
            g.username,
            chat_token(&cfg.bot_token, chat_id)
        ))
    }

    pub fn open_markup(
        &self,
        cfg: &Config,
        chat_id: i64,
        text: &str,
    ) -> Option<InlineKeyboardMarkup> {
        let link = self
            .direct_link(cfg, chat_id)
            .or_else(|| self.dm_link(cfg, chat_id))?;
        Some(InlineKeyboardBuilder::new().url_button(text, link).as_markup())
    }

    pub fn webapp_markup(
        &self,
        cfg: &Config,
        chat_id: i64,
        text: &str,
    ) -> Option<InlineKeyboardMarkup> {
        let url = self.webapp_url(cfg);
        if url.is_empty() {
            return None;
        }
        let token = chat_token(&cfg.bot_token, chat_id);
        Some(
            InlineKeyboardBuilder::new()
                .web_app_button(text, format!("{url}?c={token}"))
                .as_markup(),
        )
    }
}

impl Default for V2Links {
    fn default() -> Self {
        Self::new()
    }
}
