use std::collections::HashSet;
use std::env;

#[derive(Debug, Clone)]
pub struct Config {
    pub bot_token: String,
    pub firebase_key_path: String,
    pub firebase_json: Option<String>,
    pub db_backend: String,
    pub local_db_path: String,
    pub creator_username: String,
    pub creator_id: i64,
    pub creator_ids: HashSet<i64>,
    pub disable_whitelist: bool,
    pub summer_courage_enabled: bool,
    pub summer_win_chance_boost: i64,
    pub summer_deposit_boost: f64,
    pub api_timeout_seconds: u64,
    pub api_connect_timeout_seconds: u64,
    pub api_retry_delay_seconds: f64,
    pub duel_timeout_seconds: u64,
    pub duel_tax_percent: f64,
    pub min_duel_bet: i64,
    pub port: u16,
    pub web_server_host: String,
    pub telegram_api_url: Option<String>,
    pub drop_pending_updates: bool,
    pub v2_webapp_url: Option<String>,
    pub v2_app_short_name: String,
    pub v2_max_bet: i64,
    pub assets_root: String,
    pub web_dir: String,
    pub enable_admin_eval: bool,
}

fn env_str(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string())
        .filter(|s| !s.is_empty())
}

fn env_bool(key: &str, default: bool) -> bool {
    env::var(key)
        .ok()
        .map(|s| s.trim().eq_ignore_ascii_case("true") || s.trim() == "1")
        .unwrap_or(default)
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        dotenvy::dotenv().ok();

        let creator_id: i64 = env::var("CREATOR_ID")
            .unwrap_or_else(|_| "5416583030".to_string())
            .trim()
            .parse()
            .map_err(|_| {
                anyhow::anyhow!("CREATOR_ID must be your numeric Telegram administrator ID")
            })?;

        let mut creator_ids = HashSet::new();
        creator_ids.insert(creator_id);

        let v2_webapp_url = env_str("V2_WEBAPP_URL")
            .or_else(|| env_str("PUBLIC_URL"))
            .or_else(|| env_str("SPACE_HOST"));

        Ok(Self {
            bot_token: env_str("BOT_TOKEN").unwrap_or_default(),
            firebase_key_path: env_str("FIREBASE_KEY_PATH")
                .unwrap_or_else(|| "firebase-key.json".to_string()),
            firebase_json: env_str("FIREBASE_JSON"),
            db_backend: env_str("DB_BACKEND").unwrap_or_else(|| "auto".to_string()),
            local_db_path: env_str("LOCAL_DB_PATH")
                .unwrap_or_else(|| "data/local_db.json".to_string()),
            creator_username: env_str("CREATOR_USERNAME").unwrap_or_else(|| "z_1l1".to_string()),
            creator_id,
            creator_ids,
            disable_whitelist: env_bool("DISABLE_WHITELIST", false),
            summer_courage_enabled: env_bool("SUMMER_COURAGE_ENABLED", true),
            summer_win_chance_boost: env::var("SUMMER_WIN_CHANCE_BOOST")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(15),
            summer_deposit_boost: env::var("SUMMER_DEPOSIT_BOOST")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0.20),
            api_timeout_seconds: env::var("API_TIMEOUT_SECONDS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(30),
            api_connect_timeout_seconds: env::var("API_CONNECT_TIMEOUT_SECONDS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(12),
            api_retry_delay_seconds: env::var("API_RETRY_DELAY_SECONDS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(1.5),
            duel_timeout_seconds: env::var("DUEL_TIMEOUT_SECONDS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(60),
            duel_tax_percent: env::var("DUEL_TAX_PERCENT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0.02),
            min_duel_bet: env::var("MIN_DUEL_BET")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(50),
            port: env::var("PORT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(7860),
            web_server_host: env_str("WEB_SERVER_HOST").unwrap_or_else(|| "0.0.0.0".to_string()),
            telegram_api_url: env_str("TELEGRAM_API_URL"),
            drop_pending_updates: env_bool("DROP_PENDING_UPDATES", false),
            v2_webapp_url,
            v2_app_short_name: env_str("V2_APP_SHORT_NAME").unwrap_or_default(),
            v2_max_bet: env::var("V2_MAX_BET")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(50_000_000),
            assets_root: env_str("ASSETS_ROOT").unwrap_or_else(|| "assets".to_string()),
            web_dir: env_str("V2_WEB_DIR").unwrap_or_else(|| "v2/web".to_string()),
            enable_admin_eval: env_bool("ENABLE_ADMIN_EVAL", false),
        })
    }
}
