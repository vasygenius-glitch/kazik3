use std::collections::BTreeMap;
use std::sync::Arc;

use dashmap::DashMap;
use kazik_db::user_manager::now_secs;
use tokio::sync::Mutex;
use tokio::task::AbortHandle;

use crate::escape::escape_html;

pub const MIN_PLAYERS: usize = 2;
pub const MAX_PLAYERS: usize = 16;
pub const TG_TEXT_LIMIT: usize = 4096;
pub const BOARD_SOFT_LIMIT: usize = 3400;
pub const EVENTS_SHOW: usize = 3;
pub const EVENTS_KEEP: usize = 6;

pub const REVEAL_CHOICES: &[i64] = &[30, 45, 60, 90, 120];
pub const DISCUSSION_CHOICES: &[i64] = &[30, 60, 90, 120, 180, 300];
pub const VOTING_CHOICES: &[i64] = &[30, 45, 60, 90];
pub const FIRST_REVEAL_CHOICES: &[i64] = &[1, 2, 3];
pub const ROUND_REVEAL_CHOICES: &[i64] = &[1, 2];

pub fn shorten(text: &str, limit: usize) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = joined.chars().collect();
    if chars.len() <= limit {
        joined
    } else {
        let mut s: String = chars[..limit.saturating_sub(1)].iter().collect();
        s = s.trim_end().to_string();
        s.push('…');
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Lobby,
    Intro,
    Reveal,
    Discussion,
    Voting,
    Tiebreak,
    Epilogue,
    Finished,
}

impl Phase {
    pub fn is_voting(self) -> bool {
        matches!(self, Phase::Voting | Phase::Tiebreak)
    }

    pub fn is_over(self) -> bool {
        matches!(self, Phase::Epilogue | Phase::Finished)
    }

    pub fn in_game(self) -> bool {
        !matches!(self, Phase::Lobby | Phase::Epilogue | Phase::Finished)
    }

    pub fn title(self) -> &'static str {
        match self {
            Phase::Lobby => "🚪 Лобби",
            Phase::Intro => "📜 Брифинг",
            Phase::Reveal => "🔓 Раскрытие",
            Phase::Discussion => "💬 Обсуждение",
            Phase::Voting => "🗳 Голосование",
            Phase::Tiebreak => "⚖️ Переголосование",
            Phase::Epilogue => "📖 Эпилог",
            Phase::Finished => "🏁 Завершена",
        }
    }
}

#[derive(Clone, Debug)]
pub struct GameSettings {
    pub intro_seconds: i64,
    pub reveal_seconds: i64,
    pub discussion_seconds: i64,
    pub voting_seconds: i64,
    pub tiebreak_seconds: i64,
    pub reveals_first_round: usize,
    pub reveals_per_round: usize,
    pub allow_no_reveal: bool,
    pub use_special_cards: bool,
    pub open_votes: bool,
    pub phase_pings: bool,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            intro_seconds: 20,
            reveal_seconds: 60,
            discussion_seconds: 60,
            voting_seconds: 45,
            tiebreak_seconds: 30,
            reveals_first_round: 2,
            reveals_per_round: 1,
            allow_no_reveal: true,
            use_special_cards: true,
            open_votes: false,
            phase_pings: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BunkerCard {
    pub category_id: &'static str,
    pub category_name: &'static str,
    pub value: String,
    pub icon: &'static str,
    pub revealed: bool,
}

#[derive(Clone, Debug)]
pub struct SpecialCard {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub description: &'static str,
    pub used: bool,
}

#[derive(Clone, Debug)]
pub struct BunkerPlayer {
    pub user_id: i64,
    pub name: String,
    pub username: String,
    pub seat: usize,
    pub cards: Vec<BunkerCard>,
    pub special_card: Option<SpecialCard>,
    pub alive: bool,
    pub shielded: bool,
    pub vote_weight: f64,
    pub voted_for: Option<i64>,
    pub has_skipped: bool,
    pub is_bot: bool,
    pub reveals_this_round: usize,
    pub no_reveal_choice: bool,
    pub dm_available: bool,
    pub dm_warned: bool,
    pub prompt_message_id: Option<i64>,
    pub prompt_signature: String,
    pub dossier_message_id: Option<i64>,
}

impl BunkerPlayer {
    pub fn new(user_id: i64, name: String, username: String, seat: usize, is_bot: bool) -> Self {
        Self {
            user_id,
            name,
            username,
            seat,
            cards: Vec::new(),
            special_card: None,
            alive: true,
            shielded: false,
            vote_weight: 1.0,
            voted_for: None,
            has_skipped: false,
            is_bot,
            reveals_this_round: 0,
            no_reveal_choice: false,
            dm_available: false,
            dm_warned: false,
            prompt_message_id: None,
            prompt_signature: String::new(),
            dossier_message_id: None,
        }
    }

    pub fn safe_name(&self) -> String {
        escape_html(&self.name)
    }

    pub fn mention(&self) -> String {
        if !self.username.is_empty() {
            format!("@{}", escape_html(&self.username))
        } else {
            format!("<a href=\"tg://user?id={}\">{}</a>", self.user_id, self.safe_name())
        }
    }

    pub fn hidden_cards(&self) -> Vec<&BunkerCard> {
        self.cards.iter().filter(|c| !c.revealed).collect()
    }

    pub fn revealed_cards(&self) -> Vec<&BunkerCard> {
        self.cards.iter().filter(|c| c.revealed).collect()
    }

    pub fn card_by_cat(&self, cat_id: &str) -> Option<&BunkerCard> {
        self.cards.iter().find(|c| c.category_id == cat_id)
    }

    pub fn card_by_cat_mut(&mut self, cat_id: &str) -> Option<&mut BunkerCard> {
        self.cards.iter_mut().find(|c| c.category_id == cat_id)
    }

    pub fn reset_round_state(&mut self) {
        self.voted_for = None;
        self.has_skipped = false;
        self.reveals_this_round = 0;
        self.no_reveal_choice = false;
        self.shielded = false;
        self.vote_weight = 1.0;
    }
}

#[derive(Clone, Debug)]
pub struct Scenario {
    pub id: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    pub rarity: &'static str,
    pub intro_text: &'static str,
    pub duration_years: i64,
    pub bunker_name: &'static str,
    pub bunker_size: &'static str,
    pub bunker_rooms: &'static [&'static str],
    pub supplies: &'static str,
    pub problems: &'static [&'static str],
    pub weights: &'static [(&'static str, i64)],
}

pub struct BunkerGame {
    pub game_id: String,
    pub chat_id: i64,
    pub host_id: i64,
    pub host_name: String,
    pub phase: Phase,
    pub settings: GameSettings,
    pub players: BTreeMap<i64, BunkerPlayer>,
    pub scenario: Option<Scenario>,
    pub current_round: usize,
    pub total_rounds: usize,
    pub capacity: usize,
    pub votes: BTreeMap<i64, i64>,
    pub tie_candidates: Vec<i64>,
    pub tie_attempts: usize,
    pub consecutive_no_reveals: usize,
    pub lobby_message_id: Option<i64>,
    pub board_message_id: Option<i64>,
    pub board_signature: String,
    pub board_edited_at: f64,
    pub events: Vec<String>,
    pub timer_seconds: i64,
    pub phase_deadline: f64,
    pub is_paused: bool,
    pub paused_seconds_left: i64,
    pub phase_started_at: f64,
    pub created_at: f64,
    pub updated_at: f64,
}

impl BunkerGame {
    pub fn new(game_id: String, chat_id: i64, host_id: i64, host_name: String) -> Self {
        let now = now_secs();
        Self {
            game_id,
            chat_id,
            host_id,
            host_name,
            phase: Phase::Lobby,
            settings: GameSettings::default(),
            players: BTreeMap::new(),
            scenario: None,
            current_round: 1,
            total_rounds: 1,
            capacity: 1,
            votes: BTreeMap::new(),
            tie_candidates: Vec::new(),
            tie_attempts: 0,
            consecutive_no_reveals: 0,
            lobby_message_id: None,
            board_message_id: None,
            board_signature: String::new(),
            board_edited_at: 0.0,
            events: Vec::new(),
            timer_seconds: 0,
            phase_deadline: 0.0,
            is_paused: false,
            paused_seconds_left: 0,
            phase_started_at: now,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn touch(&mut self) {
        self.updated_at = now_secs();
    }

    pub fn alive_players(&self) -> Vec<&BunkerPlayer> {
        let mut v: Vec<&BunkerPlayer> = self.players.values().filter(|p| p.alive).collect();
        v.sort_by_key(|p| p.seat);
        v
    }

    pub fn dead_players(&self) -> Vec<&BunkerPlayer> {
        let mut v: Vec<&BunkerPlayer> = self.players.values().filter(|p| !p.alive).collect();
        v.sort_by_key(|p| p.seat);
        v
    }

    pub fn ordered_players(&self) -> Vec<&BunkerPlayer> {
        let mut v: Vec<&BunkerPlayer> = self.players.values().collect();
        v.sort_by_key(|p| p.seat);
        v
    }

    pub fn alive_count(&self) -> usize {
        self.players.values().filter(|p| p.alive).count()
    }

    pub fn host_safe_name(&self) -> String {
        escape_html(&self.host_name)
    }

    pub fn push_event(&mut self, text: impl Into<String>) {
        let t = text.into();
        if t.is_empty() {
            return;
        }
        self.events.push(t);
        if self.events.len() > EVENTS_KEEP {
            let excess = self.events.len() - EVENTS_KEEP;
            self.events.drain(..excess);
        }
        self.touch();
    }

    pub fn clear_events(&mut self) {
        self.events.clear();
    }

    pub fn reset_round_state(&mut self) {
        self.votes.clear();
        self.tie_candidates.clear();
        self.tie_attempts = 0;
        for p in self.players.values_mut() {
            p.reset_round_state();
        }
    }
}

pub struct BunkerManager {
    pub games: DashMap<String, Arc<Mutex<BunkerGame>>>,
    pub timers: DashMap<String, AbortHandle>,
    pub create_locks: DashMap<i64, Arc<Mutex<()>>>,
}

impl BunkerManager {
    pub fn new() -> Self {
        Self {
            games: DashMap::new(),
            timers: DashMap::new(),
            create_locks: DashMap::new(),
        }
    }
}

impl Default for BunkerManager {
    fn default() -> Self {
        Self::new()
    }
}
