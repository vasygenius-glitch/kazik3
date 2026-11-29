use std::collections::{HashMap, HashSet};

use kazik_db::user_manager::now_secs;
use rand::seq::SliceRandom;
use rand::Rng;
use serde_json::{json, Map, Value};

const MAX_HISTORY_LEN: usize = 160;
const MAX_OUTCOME_LEN: usize = 160;
const MAX_TRANSITION_KEYS: usize = 240;
const MAX_TRANSITION_KEYS_ORDER2: usize = 160;
const MAX_GAMES_IN_MEMORY: usize = 8;
const RECENCY_DECAY: f64 = 0.94;
const TRANSITION_DECAY: f64 = 0.96;
const RECENT_WINDOW: usize = 20;

#[derive(Debug, Clone)]
pub struct GameSpec {
    pub key: &'static str,
    pub moves: &'static [&'static str],
    pub beats: &'static [(&'static str, &'static [&'static str])],
    pub symmetric: bool,
}

pub fn get_game_spec(key: &str) -> Option<GameSpec> {
    match key {
        "thimbles" => Some(GameSpec {
            key: "thimbles",
            moves: &["0", "1", "2"],
            beats: &[],
            symmetric: false,
        }),
        "rps" => Some(GameSpec {
            key: "rps",
            moves: &["r", "s", "p"],
            beats: &[("r", &["s"]), ("s", &["p"]), ("p", &["r"])],
            symmetric: true,
        }),
        "coinflip" => Some(GameSpec {
            key: "coinflip",
            moves: &["0", "1"],
            beats: &[],
            symmetric: false,
        }),
        "blackjack" => Some(GameSpec {
            key: "blackjack",
            moves: &["h", "s"],
            beats: &[],
            symmetric: false,
        }),
        "rpsls" => Some(GameSpec {
            key: "rpsls",
            moves: &["r", "p", "s", "l", "k"],
            beats: &[
                ("r", &["s", "l"]),
                ("p", &["r", "k"]),
                ("s", &["p", "l"]),
                ("l", &["k", "p"]),
                ("k", &["s", "r"]),
            ],
            symmetric: true,
        }),
        "dice" => Some(GameSpec {
            key: "dice",
            moves: &["1", "2", "3", "4", "5", "6"],
            beats: &[],
            symmetric: false,
        }),
        "evenodd" => Some(GameSpec {
            key: "evenodd",
            moves: &["e", "o"],
            beats: &[],
            symmetric: false,
        }),
        _ => None,
    }
}

impl GameSpec {
    fn beats_target(&self, a: &str, b: &str) -> bool {
        self.beats
            .iter()
            .find(|(m, _)| *m == a)
            .is_some_and(|(_, targets)| targets.contains(&b))
    }

    pub fn outcome(&self, ai_move: &str, player_move: &str) -> i64 {
        if self.symmetric {
            if ai_move == player_move {
                0
            } else if self.beats_target(ai_move, player_move) {
                1
            } else {
                -1
            }
        } else if ai_move == player_move {
            1
        } else {
            -1
        }
    }

    pub fn counter_moves(&self, predicted_player_move: &str) -> Vec<String> {
        if self.beats.is_empty() {
            return vec![predicted_player_move.to_string()];
        }
        let counters: Vec<String> = self
            .moves
            .iter()
            .filter(|m| self.beats_target(m, predicted_player_move))
            .map(|m| (*m).to_string())
            .collect();
        if counters.is_empty() {
            self.moves.iter().map(|m| (*m).to_string()).collect()
        } else {
            counters
        }
    }
}

#[derive(Debug, Clone)]
pub struct GameSlot {
    pub h: String,
    pub o: String,
    pub t: HashMap<String, f64>,
    pub t2: HashMap<String, f64>,
    pub n: i64,
    pub w: i64,
    pub l: i64,
    pub d: i64,
    pub last: i64,
    pub streak: i64,
    pub prof: String,
}

impl Default for GameSlot {
    fn default() -> Self {
        Self {
            h: String::new(),
            o: String::new(),
            t: HashMap::new(),
            t2: HashMap::new(),
            n: 0,
            w: 0,
            l: 0,
            d: 0,
            last: 0,
            streak: 0,
            prof: "unknown".to_string(),
        }
    }
}

impl GameSlot {
    pub fn from_value(v: &Value) -> Self {
        let mut slot = Self::default();
        if let Some(obj) = v.as_object() {
            slot.h = obj.get("h").and_then(|x| x.as_str()).unwrap_or("").to_string();
            slot.o = obj.get("o").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if let Some(tm) = obj.get("t").and_then(|x| x.as_object()) {
                for (k, val) in tm {
                    if let Some(f) = val.as_f64() {
                        slot.t.insert(k.clone(), f);
                    }
                }
            }
            if let Some(t2m) = obj.get("t2").and_then(|x| x.as_object()) {
                for (k, val) in t2m {
                    if let Some(f) = val.as_f64() {
                        slot.t2.insert(k.clone(), f);
                    }
                }
            }
            slot.n = obj.get("n").and_then(|x| x.as_i64()).unwrap_or(0);
            slot.w = obj.get("w").and_then(|x| x.as_i64()).unwrap_or(0);
            slot.l = obj.get("l").and_then(|x| x.as_i64()).unwrap_or(0);
            slot.d = obj.get("d").and_then(|x| x.as_i64()).unwrap_or(0);
            slot.last = obj.get("last").and_then(|x| x.as_i64()).unwrap_or(0);
            slot.streak = obj.get("streak").and_then(|x| x.as_i64()).unwrap_or(0);
            slot.prof = obj
                .get("prof")
                .and_then(|x| x.as_str())
                .unwrap_or("unknown")
                .to_string();
        }
        slot
    }

    pub fn to_value(&self) -> Value {
        let t_map: Map<String, Value> = self
            .t
            .iter()
            .map(|(k, v)| (k.clone(), json!((*v * 1000.0).round() / 1000.0)))
            .collect();
        let t2_map: Map<String, Value> = self
            .t2
            .iter()
            .map(|(k, v)| (k.clone(), json!((*v * 1000.0).round() / 1000.0)))
            .collect();
        json!({
            "h": self.h,
            "o": self.o,
            "t": Value::Object(t_map),
            "t2": Value::Object(t2_map),
            "n": self.n,
            "w": self.w,
            "l": self.l,
            "d": self.d,
            "last": self.last,
            "streak": self.streak,
            "prof": self.prof,
        })
    }

    fn history_chars(&self) -> Vec<String> {
        self.h.chars().map(|c| c.to_string()).collect()
    }

    pub fn recent_winrate(&self) -> Option<f64> {
        let len = self.o.chars().count();
        if len < 5 {
            return None;
        }
        let tail: Vec<char> = self.o.chars().rev().take(RECENT_WINDOW).collect();
        let mut wins = 0.0;
        let mut losses = 0.0;
        for ch in tail {
            match ch {
                'W' => wins += 1.0,
                'L' => losses += 1.0,
                _ => {}
            }
        }
        let decisive = wins + losses;
        if decisive < 4.0 {
            None
        } else {
            Some(wins / decisive)
        }
    }

    pub fn record_move(&mut self, player_move: &str) {
        let moves = self.history_chars();
        if !moves.is_empty() {
            for v in self.t.values_mut() {
                *v *= TRANSITION_DECAY;
            }
            for v in self.t2.values_mut() {
                *v *= TRANSITION_DECAY;
            }
            let prev = &moves[moves.len() - 1];
            let k1 = format!("{prev}|{player_move}");
            *self.t.entry(k1).or_insert(0.0) += 1.0;

            if moves.len() >= 2 {
                let prev2 = format!("{}{}", moves[moves.len() - 2], moves[moves.len() - 1]);
                let k2 = format!("{prev2}|{player_move}");
                *self.t2.entry(k2).or_insert(0.0) += 1.0;
            }

            trim_transition_map(&mut self.t, MAX_TRANSITION_KEYS);
            trim_transition_map(&mut self.t2, MAX_TRANSITION_KEYS_ORDER2);
        }

        self.h.push_str(player_move);
        let char_cnt = self.h.chars().count();
        if char_cnt > MAX_HISTORY_LEN {
            self.h = self
                .h
                .chars()
                .skip(char_cnt - MAX_HISTORY_LEN)
                .collect();
        }
        self.last = now_secs() as i64;
        self.prof = classify_profile(&self.history_chars());
    }

    pub fn record_outcome(&mut self, outcome: i64) {
        self.n += 1;
        let ch = if outcome > 0 {
            self.w += 1;
            self.streak = if self.streak > 0 { self.streak + 1 } else { 1 };
            'W'
        } else if outcome < 0 {
            self.l += 1;
            self.streak = if self.streak < 0 { self.streak - 1 } else { -1 };
            'L'
        } else {
            self.d += 1;
            self.streak = 0;
            'D'
        };
        self.o.push(ch);
        let char_cnt = self.o.chars().count();
        if char_cnt > MAX_OUTCOME_LEN {
            self.o = self
                .o
                .chars()
                .skip(char_cnt - MAX_OUTCOME_LEN)
                .collect();
        }
        self.last = now_secs() as i64;
    }
}

fn trim_transition_map(map: &mut HashMap<String, f64>, cap: usize) {
    if map.len() <= cap {
        return;
    }
    let mut entries: Vec<(String, f64)> = map.drain().collect();
    entries.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    for (k, v) in entries.into_iter().take(cap) {
        if v > 0.01 {
            map.insert(k, v);
        }
    }
}

fn classify_profile(moves: &[String]) -> String {
    if moves.len() < 6 {
        return "unknown".to_string();
    }
    let window = &moves[moves.len().saturating_sub(24)..];
    let transitions = window.len().saturating_sub(1);
    if transitions == 0 {
        return "unknown".to_string();
    }
    let same = window
        .windows(2)
        .filter(|w| w[0] == w[1])
        .count();
    let stay_rate = same as f64 / transitions as f64;
    if stay_rate >= 0.55 {
        return "sticky".to_string();
    }
    if stay_rate <= 0.15 {
        // Check if cycling (e.g., period 2 or 3)
        if window.len() >= 6 {
            let mut match_p3 = 0;
            for i in 3..window.len() {
                if window[i] == window[i - 3] {
                    match_p3 += 1;
                }
            }
            if match_p3 as f64 / (window.len() - 3) as f64 >= 0.65 {
                return "cycler".to_string();
            }
        }
        return "switcher".to_string();
    }

    let mut counts: HashMap<&str, usize> = HashMap::new();
    for m in window {
        *counts.entry(m.as_str()).or_insert(0) += 1;
    }
    let max_cnt = counts.values().copied().max().unwrap_or(0);
    if (max_cnt as f64 / window.len() as f64) >= 0.55 {
        "biased".to_string()
    } else {
        "balanced".to_string()
    }
}

#[derive(Debug, Clone)]
pub struct Prediction {
    pub predicted_player_move: String,
    pub ai_move: String,
    pub confidence: f64,
    pub distribution: HashMap<String, f64>,
    pub used_exploration: bool,
    pub profile: String,
}

fn normalize_dist(scores: &mut HashMap<String, f64>, moves: &[&str]) {
    let sum: f64 = moves.iter().map(|m| scores.get(*m).copied().unwrap_or(0.0).max(0.0)).sum();
    if sum <= 1e-12 {
        let u = 1.0 / (moves.len() as f64);
        for m in moves {
            scores.insert((*m).to_string(), u);
        }
    } else {
        for m in moves {
            let v = scores.get(*m).copied().unwrap_or(0.0).max(0.0) / sum;
            scores.insert((*m).to_string(), v);
        }
    }
}

pub fn predict_slot(slot: &GameSlot, spec: &GameSpec) -> Prediction {
    let moves_vec = slot.history_chars();
    let valid_set: HashSet<&str> = spec.moves.iter().copied().collect();
    let n = moves_vec.len();

    let mut combined: HashMap<String, f64> = spec
        .moves
        .iter()
        .map(|m| ((*m).to_string(), 0.0))
        .collect();

    if n == 0 {
        normalize_dist(&mut combined, spec.moves);
        let mut rng = rand::thread_rng();
        let pred = (*spec.moves.choose(&mut rng).unwrap()).to_string();
        let ai_move = (*spec.counter_moves(&pred).choose(&mut rng).unwrap()).to_string();
        return Prediction {
            predicted_player_move: pred,
            ai_move,
            confidence: 0.0,
            distribution: combined,
            used_exploration: true,
            profile: slot.prof.clone(),
        };
    }

    // 1. Order-2 Markov
    let mut m2_dist: HashMap<String, f64> = HashMap::new();
    let mut m2_total = 0.0;
    if n >= 2 {
        let prefix = format!("{}{}|", moves_vec[n - 2], moves_vec[n - 1]);
        for m in spec.moves {
            let w = slot.t2.get(&format!("{prefix}{m}")).copied().unwrap_or(0.0);
            m2_dist.insert((*m).to_string(), w);
            m2_total += w;
        }
    }
    if m2_total > 0.0 {
        normalize_dist(&mut m2_dist, spec.moves);
    }

    // 2. Order-1 Markov
    let mut m1_dist: HashMap<String, f64> = HashMap::new();
    let mut m1_total = 0.0;
    let prefix1 = format!("{}|", moves_vec[n - 1]);
    for m in spec.moves {
        let w = slot.t.get(&format!("{prefix1}{m}")).copied().unwrap_or(0.0);
        m1_dist.insert((*m).to_string(), w);
        m1_total += w;
    }
    if m1_total > 0.0 {
        normalize_dist(&mut m1_dist, spec.moves);
    }

    // 3. Recency-weighted frequency
    let mut freq_dist: HashMap<String, f64> = HashMap::new();
    let mut w = 1.0_f64;
    for mv in moves_vec.iter().rev() {
        if valid_set.contains(mv.as_str()) {
            *freq_dist.entry(mv.clone()).or_insert(0.0) += w;
        }
        w *= RECENCY_DECAY;
    }
    normalize_dist(&mut freq_dist, spec.moves);

    // 4. Pattern matcher (suffix match length 4 down to 2)
    let mut pat_dist: HashMap<String, f64> = HashMap::new();
    let mut pat_total = 0.0;
    for pat_len in (2..=4).rev() {
        if n <= pat_len {
            continue;
        }
        let target_pat = &moves_vec[n - pat_len..n];
        for i in 0..(n - pat_len) {
            if &moves_vec[i..i + pat_len] == target_pat {
                let next_mv = &moves_vec[i + pat_len];
                if valid_set.contains(next_mv.as_str()) {
                    let recency_w = (i as f64 + 1.0) / (n as f64) * (pat_len as f64);
                    *pat_dist.entry(next_mv.clone()).or_insert(0.0) += recency_w;
                    pat_total += recency_w;
                }
            }
        }
        if pat_total > 0.0 {
            break;
        }
    }
    if pat_total > 0.0 {
        normalize_dist(&mut pat_dist, spec.moves);
    }

    // 5. Win-Stay / Lose-Shift heuristic
    let mut wsls_dist: HashMap<String, f64> = HashMap::new();
    let mut wsls_total = 0.0;
    let out_chars: Vec<char> = slot.o.chars().collect();
    if out_chars.len() >= 4 && moves_vec.len() >= 4 {
        let last_player_win = out_chars.last().copied() == Some('L'); // AI lost => player won
        let pairs = out_chars.len().min(moves_vec.len() - 1);
        let mut stay_on_win = 0.0;
        let mut win_cnt = 0.0;
        let mut shift_on_loss = 0.0;
        let mut loss_cnt = 0.0;
        for k in 0..pairs {
            let o_idx = out_chars.len() - 1 - k;
            let m_idx = moves_vec.len() - 1 - k;
            if m_idx == 0 {
                break;
            }
            let stayed = moves_vec[m_idx] == moves_vec[m_idx - 1];
            match out_chars[o_idx] {
                'L' => {
                    win_cnt += 1.0;
                    if stayed {
                        stay_on_win += 1.0;
                    }
                }
                'W' => {
                    loss_cnt += 1.0;
                    if !stayed {
                        shift_on_loss += 1.0;
                    }
                }
                _ => {}
            }
        }
        let last_mv = &moves_vec[n - 1];
        if last_player_win && win_cnt >= 2.0 {
            let stay_p = stay_on_win / win_cnt;
            wsls_dist.insert(last_mv.clone(), stay_p);
            let other_p = (1.0 - stay_p) / ((spec.moves.len() - 1).max(1) as f64);
            for m in spec.moves {
                if *m != last_mv {
                    wsls_dist.insert((*m).to_string(), other_p);
                }
            }
            wsls_total = 1.0;
        } else if !last_player_win && loss_cnt >= 2.0 {
            let shift_p = shift_on_loss / loss_cnt;
            wsls_dist.insert(last_mv.clone(), 1.0 - shift_p);
            let other_p = shift_p / ((spec.moves.len() - 1).max(1) as f64);
            for m in spec.moves {
                if *m != last_mv {
                    wsls_dist.insert((*m).to_string(), other_p);
                }
            }
            wsls_total = 1.0;
        }
    }

    // Weighted blend
    let w_m2 = if m2_total >= 1.5 { 0.35 } else { 0.0 };
    let w_m1 = if m1_total >= 1.0 { 0.28 } else { 0.0 };
    let w_pat = if pat_total > 0.0 { 0.22 } else { 0.0 };
    let w_wsls = if wsls_total > 0.0 { 0.15 } else { 0.0 };
    let w_freq = 0.20;

    for m in spec.moves {
        let score = w_m2 * m2_dist.get(*m).copied().unwrap_or(0.0)
            + w_m1 * m1_dist.get(*m).copied().unwrap_or(0.0)
            + w_pat * pat_dist.get(*m).copied().unwrap_or(0.0)
            + w_wsls * wsls_dist.get(*m).copied().unwrap_or(0.0)
            + w_freq * freq_dist.get(*m).copied().unwrap_or(0.0);
        combined.insert((*m).to_string(), score);
    }
    normalize_dist(&mut combined, spec.moves);

    // Argmax player move + confidence
    let mut best_move = spec.moves[0].to_string();
    let mut best_prob = -1.0_f64;
    for m in spec.moves {
        let p = combined.get(*m).copied().unwrap_or(0.0);
        if p > best_prob {
            best_prob = p;
            best_move = (*m).to_string();
        }
    }
    let uniform = 1.0 / (spec.moves.len() as f64);
    let raw_conf = if 1.0 - uniform > 1e-9 {
        ((best_prob - uniform) / (1.0 - uniform)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let sample_factor = ((n as f64) / 12.0).clamp(0.15, 1.0);
    let confidence = (raw_conf * sample_factor).clamp(0.0, 1.0);

    // Expected Value (EV) optimal AI move
    let mut best_ai_move = (*spec.counter_moves(&best_move).first().unwrap()).to_string();
    let mut best_ev = f64::NEG_INFINITY;
    for candidate_ai in spec.moves {
        let mut ev = 0.0;
        for player_m in spec.moves {
            let prob = combined.get(*player_m).copied().unwrap_or(0.0);
            ev += prob * (spec.outcome(candidate_ai, player_m) as f64);
        }
        if ev > best_ev {
            best_ev = ev;
            best_ai_move = (*candidate_ai).to_string();
        }
    }

    // Adaptive exploration if recent AI winrate is poor
    let mut rng = rand::thread_rng();
    let mut eps = 0.06_f64;
    if let Some(wr) = slot.recent_winrate() {
        if wr < 0.40 {
            eps = 0.25;
        }
    }
    let used_exploration = rng.gen::<f64>() < eps;
    let final_ai_move = if used_exploration {
        (*spec.moves.choose(&mut rng).unwrap()).to_string()
    } else {
        best_ai_move
    };

    Prediction {
        predicted_player_move: best_move,
        ai_move: final_ai_move,
        confidence,
        distribution: combined,
        used_exploration,
        profile: slot.prof.clone(),
    }
}

fn ensure_container(ai_memory: Option<&Value>) -> Map<String, Value> {
    let mut games = Map::new();
    if let Some(obj) = ai_memory.and_then(|v| v.as_object()) {
        if obj.get("v").and_then(|v| v.as_i64()) == Some(3) {
            if let Some(g) = obj.get("g").and_then(|v| v.as_object()) {
                games = g.clone();
            }
        }
    }
    games
}

fn evict_oldest_if_needed(games: &mut Map<String, Value>) {
    while games.len() > MAX_GAMES_IN_MEMORY {
        let oldest_key = games
            .iter()
            .min_by_key(|(_, v)| v.get("last").and_then(|x| x.as_i64()).unwrap_or(0))
            .map(|(k, _)| k.clone());
        if let Some(k) = oldest_key {
            games.remove(&k);
        } else {
            break;
        }
    }
}

pub fn train_on_move(ai_memory: Option<&Value>, player_move: &str, game_key: &str) -> Value {
    let mut games = ensure_container(ai_memory);
    let mut slot = games
        .get(game_key)
        .map(GameSlot::from_value)
        .unwrap_or_default();
    slot.record_move(player_move);
    games.insert(game_key.to_string(), slot.to_value());
    evict_oldest_if_needed(&mut games);
    json!({ "v": 3, "g": Value::Object(games) })
}

pub fn register_outcome(ai_memory: Option<&Value>, outcome: i64, game_key: &str) -> Value {
    let mut games = ensure_container(ai_memory);
    let mut slot = games
        .get(game_key)
        .map(GameSlot::from_value)
        .unwrap_or_default();
    slot.record_outcome(outcome);
    games.insert(game_key.to_string(), slot.to_value());
    evict_oldest_if_needed(&mut games);
    json!({ "v": 3, "g": Value::Object(games) })
}

#[derive(Debug, Clone)]
pub struct RoundReport {
    pub ai_move: String,
    pub player_move: String,
    pub outcome: i64,
    pub confidence: f64,
    pub profile: String,
    pub n: i64,
    pub ai_wins: i64,
    pub player_wins: i64,
    pub draws: i64,
    pub streak: i64,
    pub winrate_ai: f64,
}

#[derive(Debug, Clone)]
pub struct AiGameStats {
    pub total_moves: i64,
    pub rounds: i64,
    pub ai_wins: i64,
    pub player_wins: i64,
    pub draws: i64,
    pub winrate_ai: f64,
    pub streak: i64,
    pub profile: String,
    pub transition_keys: usize,
    pub slot_size_bytes: usize,
}

pub fn reset_ai_memory() -> Value {
    json!({ "v": 3, "g": {} })
}

pub fn play_round(
    ai_memory: Option<&Value>,
    game_key: &str,
    player_move: &str,
) -> (Value, RoundReport) {
    let spec = get_game_spec(game_key).unwrap_or_else(|| get_game_spec("rps").unwrap());
    let mut games = ensure_container(ai_memory);
    let mut slot = games
        .get(game_key)
        .map(GameSlot::from_value)
        .unwrap_or_default();

    let pred = predict_slot(&slot, &spec);
    let outcome = spec.outcome(&pred.ai_move, player_move);
    slot.record_move(player_move);
    slot.record_outcome(outcome);

    let total_dec = slot.w + slot.l + slot.d;
    let winrate_ai = if total_dec > 0 {
        slot.w as f64 / total_dec as f64
    } else {
        0.0
    };
    let report = RoundReport {
        ai_move: pred.ai_move,
        player_move: player_move.to_string(),
        outcome,
        confidence: pred.confidence,
        profile: slot.prof.clone(),
        n: slot.n,
        ai_wins: slot.w,
        player_wins: slot.l,
        draws: slot.d,
        streak: slot.streak,
        winrate_ai,
    };

    games.insert(game_key.to_string(), slot.to_value());
    evict_oldest_if_needed(&mut games);
    (json!({ "v": 3, "g": Value::Object(games) }), report)
}

pub fn get_ai_stats(ai_memory: Option<&Value>, game_key: &str) -> AiGameStats {
    let games = ensure_container(ai_memory);
    let slot = games
        .get(game_key)
        .map(GameSlot::from_value)
        .unwrap_or_default();
    let rounds = slot.w + slot.l + slot.d;
    let winrate_ai = if rounds > 0 {
        slot.w as f64 / rounds as f64
    } else {
        0.0
    };
    let slot_size_bytes = serde_json::to_string(&slot.to_value())
        .map(|s| s.len())
        .unwrap_or(0);
    AiGameStats {
        total_moves: slot.n,
        rounds,
        ai_wins: slot.w,
        player_wins: slot.l,
        draws: slot.d,
        winrate_ai,
        streak: slot.streak,
        profile: slot.prof,
        transition_keys: slot.t.len(),
        slot_size_bytes,
    }
}

pub fn predict_move(ai_memory: Option<&Value>, game_key: &str) -> Prediction {
    let spec = get_game_spec(game_key).unwrap_or_else(|| get_game_spec("rps").unwrap());
    let games = ensure_container(ai_memory);
    let slot = games
        .get(game_key)
        .map(GameSlot::from_value)
        .unwrap_or_default();
    predict_slot(&slot, &spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trains_and_predicts_sticky_blackjack_player() {
        let mut mem = json!({ "v": 3, "g": {} });
        for _ in 0..12 {
            mem = train_on_move(Some(&mem), "h", "blackjack");
            mem = register_outcome(Some(&mem), 1, "blackjack");
        }
        let pred = predict_move(Some(&mem), "blackjack");
        assert_eq!(pred.predicted_player_move, "h");
        assert_eq!(pred.profile, "sticky");
        assert!(pred.confidence > 0.5);
    }

    #[test]
    fn v3_schema_compatible() {
        let mem = train_on_move(None, "r", "rps");
        assert_eq!(mem["v"], 3);
        assert_eq!(mem["g"]["rps"]["h"], "r");
        let mem2 = train_on_move(Some(&mem), "s", "rps");
        assert_eq!(mem2["g"]["rps"]["h"], "rs");
        assert!(mem2["g"]["rps"]["t"]["r|s"].as_f64().unwrap() > 0.9);
    }

    #[test]
    fn play_round_and_stats_work() {
        let (mem, report) = play_round(None, "rps", "r");
        assert_eq!(report.player_move, "r");
        assert_eq!(report.n, 1);
        let stats = get_ai_stats(Some(&mem), "rps");
        assert_eq!(stats.rounds, 1);
        assert!(stats.slot_size_bytes > 0);
        let reset = reset_ai_memory();
        assert_eq!(reset["v"], 3);
    }
}
