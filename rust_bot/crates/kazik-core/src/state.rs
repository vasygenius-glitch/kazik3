use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use dashmap::{DashMap, DashSet};
use kazik_db::{Database, GlobalCache, UserManager};
use kazik_tg::BotClient;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::bunker::BunkerManager;
use crate::cards::Card;
use crate::casino_utils::ConfirmLockStore;
use crate::chances::ChancesManager;
use crate::config::Config;
use crate::economy_utils::TaxCache;
use crate::handlers::battle_pass::BattlePassStore;
use crate::handlers::crash::CrashStore;
use crate::middleware::MiddlewareState;
use crate::runtime::RuntimeStatus;
use crate::spy::SpyCacheState;
use crate::v2::links::V2Links;
use crate::v2::security::{HandleStore, RateLimiter};
use crate::v2::settings::V2SettingsStore;

#[derive(Clone, Debug, Default)]
pub struct ChatStatDelta {
    pub full_name: String,
    pub week_inc: i64,
    pub all_time_inc: i64,
}

#[derive(Clone, Debug, Default)]
pub struct AdminFsmState {
    pub step: String,
    pub chat_id: i64,
    pub menu_message_id: Option<i64>,
    pub target_user_id: Option<i64>,
    pub banker_id: Option<i64>,
    pub clan_name: Option<String>,
    pub game_name: Option<String>,
    pub item_id: Option<String>,
    pub cat_code: usize,
    pub target_chat_id: Option<i64>,
    pub promo_code: Option<String>,
    pub promo_reward: i64,
    pub coin_ticker: Option<String>,
    pub creditor_key: Option<String>,
    pub creditor_name: Option<String>,
    pub target_name: Option<String>,
    pub debt_keys: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct CardDuel {
    pub chat_id: i64,
    pub p1_id: i64,
    pub p1_mention: String,
    pub p2_id: i64,
    pub p2_mention: String,
    pub expires_at: f64,
}

#[derive(Clone, Debug)]
pub struct HgPlayer {
    pub id: i64,
    pub name: String,
    pub health: i64,
    pub is_vip: bool,
    pub has_condom: bool,
    pub diseases: Vec<String>,
    pub bet_paid: i64,
}

#[derive(Clone, Debug)]
pub struct HgGame {
    pub state: String,
    pub players: Vec<HgPlayer>,
    pub bet: i64,
    pub host_id: i64,
    pub host_name: String,
    pub expires: f64,
}

#[derive(Clone, Debug)]
pub struct PendingMiniGame {
    pub user_id: i64,
    pub bonus: i64,
    pub expires_at: f64,
}

#[derive(Clone, Debug)]
pub struct BlackjackSession {
    pub game_id: String,
    pub user_id: i64,
    pub chat_id: i64,
    pub full_name: String,
    pub bet: i64,
    pub player_cards: Vec<Card>,
    pub dealer_cards: Vec<Card>,
    pub title: String,
    pub processing: bool,
}

#[derive(Clone, Debug)]
pub struct IncassSession {
    pub money: i64,
    pub risk: i64,
    pub step: i64,
    pub earning_mult: f64,
    pub next_jump: i64,
}

#[derive(Clone, Debug)]
pub struct LoanOffer {
    pub amount: i64,
    pub percent: i64,
    pub term_days: i64,
    pub chat_id: i64,
    pub lender_id: i64,
    pub borrower_id: i64,
    pub guarantor_id: Option<i64>,
    pub created_at: i64,
}

#[derive(Clone, Debug)]
pub enum DealKind {
    Contract { text: String },
    Trade { price: i64, item: String, condition: String },
    Inheritance,
}

#[derive(Clone, Debug)]
pub struct DealOffer {
    pub kind: DealKind,
    pub from_id: i64,
    pub to_id: i64,
}

#[derive(Clone, Debug)]
pub struct EscortOffer {
    pub amount: i64,
    pub client_id: i64,
    pub hooker_id: i64,
    pub deal_type: String,
}

#[derive(Clone, Debug)]
pub struct DuelPlayer {
    pub id: i64,
    pub name: String,
    pub acc: i64,
    pub cover: bool,
}

#[derive(Clone, Debug)]
pub struct TacticalDuel {
    pub active: bool,
    pub bet: i64,
    pub proposer_id: i64,
    pub target_id: i64,
    pub proposer_name: String,
    pub target_name: String,
    pub p1: DuelPlayer,
    pub p2: DuelPlayer,
    pub turn: i64,
    pub timestamp: f64,
}

#[derive(Clone, Debug)]
pub struct ClanInvite {
    pub target: i64,
    pub clan_name: String,
}

#[derive(Clone, Debug)]
pub struct RpsGame {
    pub uid: i64,
    pub bet: i64,
    pub ts: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct CupsDifficultyInfo {
    pub code: &'static str,
    pub title: &'static str,
    pub emoji: &'static str,
    pub cups: usize,
    pub balls: usize,
    pub multiplier: f64,
    pub base_win_chance: i64,
    pub description: &'static str,
}

#[derive(Clone, Debug)]
pub struct CupsGame {
    pub game_id: String,
    pub chat_id: i64,
    pub user_id: i64,
    pub full_name: String,
    pub bet: i64,
    pub difficulty: &'static CupsDifficultyInfo,
    pub winning_cups: Vec<usize>,
    pub message_id: Option<i64>,
    pub created_at: f64,
    pub finished: bool,
    pub cancel_flag: Arc<AtomicBool>,
}

#[derive(Clone, Debug, Default)]
pub struct CupsPlayerStats {
    pub games: i64,
    pub wins: i64,
    pub losses: i64,
    pub total_bet: i64,
    pub total_won: i64,
    pub total_lost: i64,
    pub biggest_win: i64,
    pub biggest_loss: i64,
    pub current_streak: i64,
    pub best_streak: i64,
    pub worst_streak: i64,
    pub last_difficulty: String,
}

#[derive(Clone, Debug)]
pub struct JackpotPlayer {
    pub id: i64,
    pub name: String,
    pub bet: i64,
    pub luck_bonus: i64,
}

#[derive(Clone, Debug)]
pub struct JackpotLobby {
    pub chat_id: i64,
    pub host_id: i64,
    pub min_bet: i64,
    pub state: String,
    pub players: Vec<JackpotPlayer>,
    pub expires: f64,
    pub message_id: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct DiceDuelSession {
    pub chat_id: i64,
    pub challenger_id: i64,
    pub challenger_name: String,
    pub target_id: i64,
    pub target_name: String,
    pub bet: i64,
    pub message_id: Option<i64>,
    pub created_at: f64,
    pub state: String,
    pub target_debited: bool,
}

#[derive(Clone, Debug)]
pub struct PokerSession {
    pub game_id: String,
    pub user_id: i64,
    pub chat_id: i64,
    pub full_name: String,
    pub bet: i64,
    pub cards: Vec<Card>,
    pub held_indices: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct PokerStats {
    pub games: i64,
    pub wins: i64,
    pub best: String,
    pub biggest_win: i64,
    pub total_won: i64,
}

pub struct AppState {
    pub config: Config,
    pub bot: Arc<BotClient>,
    pub db: Arc<dyn Database>,
    pub user_mgr: Arc<UserManager>,
    pub cache: Arc<GlobalCache>,
    pub runtime_status: Arc<RuntimeStatus>,
    pub tax_cache: TaxCache,
    pub chances: ChancesManager,
    pub confirm_locks: ConfirmLockStore,
    pub active_work_games: DashMap<String, PendingMiniGame>,
    pub active_crime_games: DashMap<String, PendingMiniGame>,
    pub active_bj_games: DashMap<(i64, i64), BlackjackSession>,
    pub promo_locks: DashMap<String, Arc<Mutex<()>>>,
    pub bank_cache: DashMap<(i64, String), Value>,
    pub active_incass: DashMap<String, IncassSession>,
    pub active_loans: DashMap<String, LoanOffer>,
    pub active_deals: DashMap<String, DealOffer>,
    pub active_escorts: DashMap<String, EscortOffer>,
    pub active_marriages: DashMap<String, i64>,
    pub active_duels: DashMap<String, TacticalDuel>,
    pub active_clan_invites: DashMap<String, ClanInvite>,
    pub active_clan_raids: DashMap<String, f64>,
    pub clan_locks: DashMap<(i64, String), Arc<Mutex<()>>>,
    pub active_rps_games: DashMap<(i64, i64), RpsGame>,
    pub pending_rps_bets: DashSet<(i64, i64)>,
    pub active_cups_games: DashMap<String, CupsGame>,
    pub cups_stats: DashMap<(i64, i64), CupsPlayerStats>,
    pub cups_cooldowns: DashMap<(i64, i64), f64>,
    pub active_jackpots: DashMap<i64, JackpotLobby>,
    pub jackpot_locks: DashMap<i64, Arc<Mutex<()>>>,
    pub active_dice_duels: DashMap<(i64, i64), DiceDuelSession>,
    pub pending_dice_duels_for_target: DashMap<(i64, i64), (i64, i64)>,
    pub dice_duel_creation_lock: Mutex<()>,
    pub active_poker_games: DashMap<(i64, i64), PokerSession>,
    pub poker_stats: DashMap<i64, PokerStats>,
    pub crash_store: Arc<CrashStore>,
    pub crypto_lock: Mutex<()>,
    pub stocks_lock: Mutex<()>,
    pub card_cooldowns: DashMap<(i64, i64, &'static str), f64>,
    pub active_card_openings: DashSet<(i64, i64)>,
    pub active_card_duels: DashMap<String, CardDuel>,
    pub bunker: Arc<BunkerManager>,
    pub active_hg_games: DashMap<i64, HgGame>,
    pub hg_locks: DashMap<i64, Arc<Mutex<()>>>,
    pub battle_pass: Arc<BattlePassStore>,
    pub bot_username: Mutex<Option<String>>,
    pub middleware: MiddlewareState,
    pub v2_settings: V2SettingsStore,
    pub v2_links: V2Links,
    pub v2_handles: HandleStore,
    pub v2_limiter: RateLimiter,
    pub whitelist_cache: Mutex<Option<std::collections::HashMap<i64, String>>>,
    pub banned_chats_cache: Mutex<Option<HashSet<i64>>>,
    pub bank_locks: DashMap<(i64, i64), Arc<Mutex<()>>>,
    pub y1337o_lock: Mutex<Y1337oBlockState>,
    pub log_buffer: std::sync::Mutex<Vec<String>>,
    pub log_chat_id_cache: Mutex<Option<i64>>,
    pub spy_state: Mutex<SpyCacheState>,
    pub locked_chats_cache: Mutex<Option<Vec<i64>>>,
    pub lock_spam_cache: DashMap<i64, f64>,
    pub chat_stats_batch: DashMap<(i64, i64), ChatStatDelta>,
    pub chat_stats_cache: DashMap<(i64, i64), Value>,
    pub admin_fsm: DashMap<(i64, i64), AdminFsmState>,
    pub admin_confirmations: DashMap<(i64, i64), (String, f64)>,
    pub season_transition_lock: Mutex<()>,
}

#[derive(Default)]
pub struct Y1337oBlockState {
    pub loaded: bool,
    pub blocked_until: Option<f64>,
    pub user_id: Option<i64>,
}

impl AppState {
    pub fn new(
        config: Config,
        bot: Arc<BotClient>,
        db: Arc<dyn Database>,
        user_mgr: Arc<UserManager>,
        cache: Arc<GlobalCache>,
        runtime_status: Arc<RuntimeStatus>,
    ) -> Self {
        let data_dir = std::path::Path::new(&config.local_db_path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("data"));
        Self {
            config,
            bot,
            db,
            user_mgr,
            cache,
            runtime_status,
            tax_cache: TaxCache::new(),
            chances: ChancesManager::new(),
            confirm_locks: ConfirmLockStore::new(),
            active_work_games: DashMap::new(),
            active_crime_games: DashMap::new(),
            active_bj_games: DashMap::new(),
            promo_locks: DashMap::new(),
            bank_cache: DashMap::new(),
            active_incass: DashMap::new(),
            active_loans: DashMap::new(),
            active_deals: DashMap::new(),
            active_escorts: DashMap::new(),
            active_marriages: DashMap::new(),
            active_duels: DashMap::new(),
            active_clan_invites: DashMap::new(),
            active_clan_raids: DashMap::new(),
            clan_locks: DashMap::new(),
            active_rps_games: DashMap::new(),
            pending_rps_bets: DashSet::new(),
            active_cups_games: DashMap::new(),
            cups_stats: DashMap::new(),
            cups_cooldowns: DashMap::new(),
            active_jackpots: DashMap::new(),
            jackpot_locks: DashMap::new(),
            active_dice_duels: DashMap::new(),
            pending_dice_duels_for_target: DashMap::new(),
            dice_duel_creation_lock: Mutex::new(()),
            active_poker_games: DashMap::new(),
            poker_stats: DashMap::new(),
            crash_store: Arc::new(CrashStore::new(data_dir.clone())),
            crypto_lock: Mutex::new(()),
            stocks_lock: Mutex::new(()),
            card_cooldowns: DashMap::new(),
            active_card_openings: DashSet::new(),
            active_card_duels: DashMap::new(),
            bunker: Arc::new(BunkerManager::new()),
            active_hg_games: DashMap::new(),
            hg_locks: DashMap::new(),
            battle_pass: Arc::new(BattlePassStore::new(data_dir)),
            bot_username: Mutex::new(None),
            middleware: MiddlewareState::new(),
            v2_settings: V2SettingsStore::new(),
            v2_links: V2Links::new(),
            v2_handles: HandleStore::new(),
            v2_limiter: RateLimiter::new(45, 5.0),
            whitelist_cache: Mutex::new(None),
            banned_chats_cache: Mutex::new(None),
            bank_locks: DashMap::new(),
            y1337o_lock: Mutex::new(Y1337oBlockState::default()),
            log_buffer: std::sync::Mutex::new(Vec::new()),
            log_chat_id_cache: Mutex::new(None),
            spy_state: Mutex::new(SpyCacheState::default()),
            locked_chats_cache: Mutex::new(None),
            lock_spam_cache: DashMap::new(),
            chat_stats_batch: DashMap::new(),
            chat_stats_cache: DashMap::new(),
            admin_fsm: DashMap::new(),
            admin_confirmations: DashMap::new(),
            season_transition_lock: Mutex::new(()),
        }
    }

    pub fn bot_id(&self) -> i64 {
        self.bot.bot_id()
    }

    pub async fn remove_from_whitelist(&self, chat_id: i64) -> bool {
        let mut guard = self.whitelist_cache.lock().await;
        if guard.is_none() {
            drop(guard);
            let _ = self.get_whitelist(false).await;
            guard = self.whitelist_cache.lock().await;
        }
        let Some(wl) = guard.as_mut() else {
            return false;
        };
        if wl.remove(&chat_id).is_none() {
            return false;
        }
        let mut save_obj = serde_json::Map::new();
        for (k, v) in wl.iter() {
            save_obj.insert(k.to_string(), Value::String(v.clone()));
        }
        let _ = self
            .db
            .set_doc(
                "bot_settings/whitelist",
                serde_json::json!({ "allowed_chats": save_obj }),
                false,
            )
            .await;
        true
    }

    pub async fn is_whitelist_loaded(&self) -> bool {
        self.whitelist_cache.lock().await.is_some()
    }

    pub async fn get_whitelist(&self, force_reload: bool) -> std::collections::HashMap<i64, String> {
        let mut guard = self.whitelist_cache.lock().await;
        if !force_reload {
            if let Some(wl) = &*guard {
                return wl.clone();
            }
        }
        let mut map = std::collections::HashMap::new();
        match self.db.get_doc("bot_settings/whitelist").await {
            Ok(Some(doc)) => {
                if let Some(allowed) = doc.get("allowed_chats") {
                    if let Some(obj) = allowed.as_object() {
                        for (k, v) in obj {
                            if let Ok(cid) = k.trim().parse::<i64>() {
                                map.insert(cid, v.as_str().unwrap_or("Unknown Group").to_string());
                            }
                        }
                    } else if let Some(arr) = allowed.as_array() {
                        for k in arr {
                            if let Some(cid) = k.as_i64().or_else(|| k.as_str().and_then(|s| s.parse().ok())) {
                                map.insert(cid, "Unknown Group".to_string());
                            }
                        }
                    }
                }
                *guard = Some(map.clone());
                map
            }
            Ok(None) => {
                *guard = Some(map.clone());
                map
            }
            Err(e) => {
                tracing::warn!("get_whitelist DB error (keeping previous cache): {e}");
                guard.clone().unwrap_or_default()
            }
        }
    }

    pub async fn add_to_whitelist(&self, chat_id: i64, chat_title: &str) -> bool {
        if !self.is_whitelist_loaded().await {
            let _ = self.get_whitelist(false).await;
        }
        let mut guard = self.whitelist_cache.lock().await;
        let Some(wl) = guard.as_mut() else {
            // Never overwrite bot_settings/whitelist if initial load from DB failed!
            return false;
        };
        let title = if chat_title.trim().is_empty() {
            "Unknown Group".to_string()
        } else {
            chat_title.trim().to_string()
        };
        if wl.get(&chat_id) == Some(&title) {
            return false;
        }
        wl.insert(chat_id, title);
        // Serialize the FULL allowed_chats map so Firestore never wipes existing chats.
        let mut save_obj = serde_json::Map::new();
        for (k, v) in wl.iter() {
            save_obj.insert(k.to_string(), Value::String(v.clone()));
        }
        let _ = self
            .db
            .set_doc(
                "bot_settings/whitelist",
                serde_json::json!({ "allowed_chats": save_obj }),
                false,
            )
            .await;
        true
    }

    pub async fn get_banned_chats(&self, force_reload: bool) -> HashSet<i64> {
        let mut guard = self.banned_chats_cache.lock().await;
        if !force_reload {
            if let Some(set) = &*guard {
                return set.clone();
            }
        }
        let mut set = HashSet::new();
        match self.db.get_doc("bot_settings/banned_chats").await {
            Ok(Some(doc)) => {
                if let Some(arr) = doc.get("chats").and_then(|v| v.as_array()) {
                    for item in arr {
                        if let Some(cid) = item
                            .as_i64()
                            .or_else(|| item.as_str().and_then(|s| s.parse().ok()))
                        {
                            set.insert(cid);
                        }
                    }
                }
                *guard = Some(set.clone());
                set
            }
            Ok(None) => {
                *guard = Some(set.clone());
                set
            }
            Err(e) => {
                tracing::warn!("get_banned_chats DB error (keeping previous cache): {e}");
                guard.clone().unwrap_or_default()
            }
        }
    }

    pub async fn ban_chat(&self, chat_id: i64) -> bool {
        let _ = self.get_banned_chats(false).await;
        let mut guard = self.banned_chats_cache.lock().await;
        let Some(set) = guard.as_mut() else {
            return false;
        };
        if !set.insert(chat_id) {
            drop(guard);
            let _ = self.remove_from_whitelist(chat_id).await;
            return false;
        }
        let arr: Vec<Value> = set.iter().map(|c| serde_json::json!(c)).collect();
        let _ = self
            .db
            .set_doc(
                "bot_settings/banned_chats",
                serde_json::json!({ "chats": arr }),
                false,
            )
            .await;
        drop(guard);
        let _ = self.remove_from_whitelist(chat_id).await;
        true
    }

    pub async fn unban_chat(&self, chat_id: i64) -> bool {
        let _ = self.get_banned_chats(false).await;
        let mut guard = self.banned_chats_cache.lock().await;
        let Some(set) = guard.as_mut() else {
            return false;
        };
        if !set.remove(&chat_id) {
            return false;
        }
        let arr: Vec<Value> = set.iter().map(|c| serde_json::json!(c)).collect();
        let _ = self
            .db
            .set_doc(
                "bot_settings/banned_chats",
                serde_json::json!({ "chats": arr }),
                false,
            )
            .await;
        true
    }

    pub fn get_bank_lock(&self, chat_id: i64, banker_id: i64) -> Arc<Mutex<()>> {
        self.bank_locks
            .entry((chat_id, banker_id))
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    pub fn sweep_stale_maps(&self) {
        let now = kazik_db::user_manager::now_secs();
        let stale_promo: Vec<String> = self
            .promo_locks
            .iter()
            .filter(|e| Arc::strong_count(e.value()) == 1 && e.value().try_lock().is_ok())
            .map(|e| e.key().clone())
            .collect();
        for k in stale_promo {
            self.promo_locks
                .remove_if(&k, |_, v| Arc::strong_count(v) == 1 && v.try_lock().is_ok());
        }
        self.lock_spam_cache.retain(|_, ts| now - *ts < 300.0);
        self.admin_confirmations.retain(|_, (_, ts)| now - *ts < 600.0);
        self.cups_cooldowns.retain(|_, ts| now - *ts < 300.0);
        self.card_cooldowns.retain(|_, ts| now - *ts < 3600.0);
        self.active_deals.retain(|_, _| self.active_deals.len() < 2000);
        self.active_escorts.retain(|_, _| self.active_escorts.len() < 2000);
        self.active_clan_invites
            .retain(|_, _| self.active_clan_invites.len() < 2000);
        self.active_clan_raids.retain(|_, ts| now - *ts < 7200.0);
        self.active_work_games.retain(|_, g| now <= g.expires_at);
        self.active_crime_games.retain(|_, g| now <= g.expires_at);
        self.active_bj_games
            .retain(|_, _| self.active_bj_games.len() < 2000);
        self.active_duels.retain(|_, d| d.active || d.bet >= 0);
        if self.bank_locks.len() > 2000 {
            let bkeys: Vec<(i64, i64)> = self
                .bank_locks
                .iter()
                .filter(|e| Arc::strong_count(e.value()) == 1 && e.value().try_lock().is_ok())
                .map(|e| *e.key())
                .collect();
            for k in bkeys {
                self.bank_locks
                    .remove_if(&k, |_, v| Arc::strong_count(v) == 1 && v.try_lock().is_ok());
            }
        }
    }
}
