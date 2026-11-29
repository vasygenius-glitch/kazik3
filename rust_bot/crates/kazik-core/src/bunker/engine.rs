use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use kazik_db::user_manager::now_secs;
use rand::seq::SliceRandom;
use rand::Rng;
use tokio::sync::Mutex;

use super::data::{calculate_bunker_capacity, CATEGORIES, HEALTHY_VALUE, SCENARIOS};
use super::deck::{deal_hands, deal_special_cards, random_value_for};
use super::models::{
    shorten, BunkerGame, BunkerManager, BunkerPlayer, Phase, DISCUSSION_CHOICES,
    FIRST_REVEAL_CHOICES, MAX_PLAYERS, MIN_PLAYERS, REVEAL_CHOICES, ROUND_REVEAL_CHOICES,
    VOTING_CHOICES,
};
use crate::escape::escape_html;

pub const GAME_TTL_SECONDS: f64 = 6.0 * 3600.0;

pub const BOT_NAMES: &[&str] = &[
    "🤖 Ева",
    "🤖 Валли",
    "🤖 Т-800",
    "🤖 Джарвис",
    "🤖 Бэндер",
    "🤖 Марвин",
    "🤖 HAL-9000",
    "🤖 R2-D2",
    "🤖 C-3PO",
    "🤖 Оптимус",
    "🤖 Альтрон",
    "🤖 Аэлита",
];

pub fn category_name_icon(cat_id: &str) -> Option<(&'static str, &'static str)> {
    CATEGORIES
        .iter()
        .find(|&&(cid, _, _)| cid == cat_id)
        .map(|&(_, name, icon)| (name, icon))
}

pub fn cleanup_stale_games(mgr: &BunkerManager) {
    let now = now_secs();
    let stale: Vec<String> = mgr
        .games
        .iter()
        .filter_map(|e| {
            if let Ok(g) = e.value().try_lock() {
                if g.phase == Phase::Finished || (now - g.updated_at) > GAME_TTL_SECONDS {
                    return Some(e.key().clone());
                }
            }
            None
        })
        .collect();
    for gid in stale {
        if let Some((_, ah)) = mgr.timers.remove(&gid) {
            ah.abort();
        }
        mgr.games.remove(&gid);
    }
}

pub fn new_game_id(mgr: &BunkerManager, chat_id: i64) -> String {
    let base = format!("b{}{}", chat_id.unsigned_abs() % 100_000, (now_secs() as i64) % 10_000);
    let mut gid = base.clone();
    let mut n = 0;
    while mgr.games.contains_key(&gid) {
        n += 1;
        gid = format!("{base}x{n}");
    }
    gid
}

pub fn create_new_game(
    mgr: &BunkerManager,
    game_id: String,
    chat_id: i64,
    host_id: i64,
    host_name: String,
) -> Arc<Mutex<BunkerGame>> {
    cleanup_stale_games(mgr);
    let game = Arc::new(Mutex::new(BunkerGame::new(
        game_id.clone(),
        chat_id,
        host_id,
        host_name,
    )));
    mgr.games.insert(game_id, Arc::clone(&game));
    game
}

pub fn get_game(mgr: &BunkerManager, game_id: &str) -> Option<Arc<Mutex<BunkerGame>>> {
    mgr.games.get(game_id).map(|g| Arc::clone(g.value()))
}

pub async fn get_game_by_chat(mgr: &BunkerManager, chat_id: i64) -> Option<Arc<Mutex<BunkerGame>>> {
    let candidates: Vec<Arc<Mutex<BunkerGame>>> =
        mgr.games.iter().map(|e| Arc::clone(e.value())).collect();
    let mut best: Option<(f64, Arc<Mutex<BunkerGame>>)> = None;
    for g_arc in candidates {
        let g = g_arc.lock().await;
        if g.chat_id == chat_id && g.phase != Phase::Finished {
            if best.as_ref().is_none_or(|(ts, _)| g.created_at > *ts) {
                best = Some((g.created_at, Arc::clone(&g_arc)));
            }
        }
    }
    best.map(|(_, g)| g)
}

pub async fn find_player_game(mgr: &BunkerManager, user_id: i64) -> Option<Arc<Mutex<BunkerGame>>> {
    let candidates: Vec<Arc<Mutex<BunkerGame>>> =
        mgr.games.iter().map(|e| Arc::clone(e.value())).collect();
    let mut best: Option<(f64, Arc<Mutex<BunkerGame>>)> = None;
    for g_arc in candidates {
        let g = g_arc.lock().await;
        if g.players.contains_key(&user_id) && g.phase != Phase::Finished {
            if best.as_ref().is_none_or(|(ts, _)| g.updated_at > *ts) {
                best = Some((g.updated_at, Arc::clone(&g_arc)));
            }
        }
    }
    best.map(|(_, g)| g)
}

pub fn drop_game(mgr: &BunkerManager, game_id: &str) {
    if let Some((_, ah)) = mgr.timers.remove(game_id) {
        ah.abort();
    }
    mgr.games.remove(game_id);
}

pub fn add_player(
    game: &mut BunkerGame,
    user_id: i64,
    name: &str,
    username: &str,
    is_bot: bool,
) -> (bool, String) {
    if game.phase != Phase::Lobby {
        return (false, "Игра уже началась — присоединиться нельзя.".to_string());
    }
    if game.players.contains_key(&user_id) {
        return (false, "Вы уже в лобби.".to_string());
    }
    if game.players.len() >= MAX_PLAYERS {
        return (false, format!("Лобби заполнено (максимум {MAX_PLAYERS})."));
    }
    let clean: String = name.trim().chars().take(32).collect();
    let clean = if clean.is_empty() {
        format!("Игрок {}", game.players.len() + 1)
    } else {
        clean
    };
    let seat = game.players.len() + 1;
    let player = BunkerPlayer::new(user_id, clean.clone(), username.to_string(), seat, is_bot);
    game.players.insert(user_id, player);
    game.touch();
    (true, format!("{clean}, вы в лобби!"))
}

pub fn remove_player(game: &mut BunkerGame, user_id: i64) -> (bool, String) {
    if game.phase != Phase::Lobby {
        return (false, "Выйти можно только до старта.".to_string());
    }
    if game.players.remove(&user_id).is_none() {
        return (false, "Вас нет в лобби.".to_string());
    }
    let mut keys: Vec<i64> = game.ordered_players().into_iter().map(|p| p.user_id).collect();
    for (idx, uid) in keys.drain(..).enumerate() {
        if let Some(p) = game.players.get_mut(&uid) {
            p.seat = idx + 1;
        }
    }
    if user_id == game.host_id && !game.players.is_empty() {
        if let Some((uid, name)) = game
            .ordered_players()
            .into_iter()
            .next()
            .map(|p| (p.user_id, p.name.clone()))
        {
            game.host_id = uid;
            game.host_name = name;
        }
    }
    game.touch();
    (true, "Вы покинули лобби.".to_string())
}

pub fn add_test_bot(game: &mut BunkerGame) -> (bool, String) {
    if game.phase != Phase::Lobby {
        return (false, "Ботов можно добавлять только в лобби.".to_string());
    }
    let taken: HashSet<String> = game.players.values().map(|p| p.name.clone()).collect();
    let name = BOT_NAMES
        .iter()
        .find(|&&n| !taken.contains(n))
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("🤖 Бот #{}", game.players.len() + 1));
    let mut uid = {
        let mut rng = rand::thread_rng();
        900_000_000_i64 + rng.gen_range(1..=9_999_999)
    };
    while game.players.contains_key(&uid) {
        uid += 1;
    }
    add_player(game, uid, &name, "", true)
}

pub fn remove_test_bot(game: &mut BunkerGame) -> (bool, String) {
    let last_bot_id = game
        .ordered_players()
        .into_iter()
        .rev()
        .find(|p| p.is_bot)
        .map(|p| p.user_id);
    let Some(bot_id) = last_bot_id else {
        return (false, "Тестовых ботов нет.".to_string());
    };
    remove_player(game, bot_id)
}

fn cycle_i64(choices: &[i64], cur: i64) -> i64 {
    let idx = choices.iter().position(|&v| v == cur);
    match idx {
        Some(i) => choices[(i + 1) % choices.len()],
        None => choices[0],
    }
}

pub fn cycle_setting(game: &mut BunkerGame, key: &str) -> (bool, String) {
    if game.phase != Phase::Lobby {
        return (false, "Настройки меняются только до старта.".to_string());
    }
    let msg = match key {
        "reveal" => {
            game.settings.reveal_seconds = cycle_i64(REVEAL_CHOICES, game.settings.reveal_seconds);
            format!("🔓 Раскрытие: {}", game.settings.reveal_seconds)
        }
        "disc" => {
            game.settings.discussion_seconds =
                cycle_i64(DISCUSSION_CHOICES, game.settings.discussion_seconds);
            format!("💬 Обсуждение: {}", game.settings.discussion_seconds)
        }
        "vote" => {
            game.settings.voting_seconds = cycle_i64(VOTING_CHOICES, game.settings.voting_seconds);
            format!("🗳 Голосование: {}", game.settings.voting_seconds)
        }
        "first" => {
            game.settings.reveals_first_round =
                cycle_i64(FIRST_REVEAL_CHOICES, game.settings.reveals_first_round as i64) as usize;
            format!("🃏 1-й раунд: {}", game.settings.reveals_first_round)
        }
        "per" => {
            game.settings.reveals_per_round =
                cycle_i64(ROUND_REVEAL_CHOICES, game.settings.reveals_per_round as i64) as usize;
            format!("🃏 Далее: {}", game.settings.reveals_per_round)
        }
        "nore" => {
            game.settings.allow_no_reveal = !game.settings.allow_no_reveal;
            format!(
                "🙈 Можно скрыть: {}",
                if game.settings.allow_no_reveal { "да" } else { "нет" }
            )
        }
        "spec" => {
            game.settings.use_special_cards = !game.settings.use_special_cards;
            format!(
                "✨ Спецкарты: {}",
                if game.settings.use_special_cards { "да" } else { "нет" }
            )
        }
        "open" => {
            game.settings.open_votes = !game.settings.open_votes;
            format!(
                "👁 Открытые голоса: {}",
                if game.settings.open_votes { "да" } else { "нет" }
            )
        }
        "ping" => {
            game.settings.phase_pings = !game.settings.phase_pings;
            format!(
                "🔔 Пинги фаз: {}",
                if game.settings.phase_pings { "да" } else { "нет" }
            )
        }
        _ => return (false, "Неизвестная настройка.".to_string()),
    };
    game.touch();
    (true, msg)
}

pub fn phase_duration(game: &BunkerGame, phase: Phase) -> i64 {
    let s = &game.settings;
    let base = match phase {
        Phase::Intro => s.intro_seconds,
        Phase::Reveal => s.reveal_seconds,
        Phase::Discussion => s.discussion_seconds,
        Phase::Voting => s.voting_seconds,
        Phase::Tiebreak => s.tiebreak_seconds,
        _ => 0,
    };
    if std::env::var("KAZIK_FAST_ANIM").as_deref() == Ok("1") && base > 0 {
        return base.min(5);
    }
    base
}

pub fn set_phase(game: &mut BunkerGame, phase: Phase, timer: Option<i64>) {
    game.phase = phase;
    let dur = timer.unwrap_or_else(|| phase_duration(game, phase)).max(0);
    let now = now_secs();
    game.timer_seconds = dur;
    game.phase_deadline = if dur > 0 { now + dur as f64 } else { 0.0 };
    game.phase_started_at = now;
    game.board_signature.clear();
    game.touch();
}

pub fn seconds_left(game: &BunkerGame) -> i64 {
    if game.is_paused {
        return game.paused_seconds_left.max(0);
    }
    if game.phase_deadline > 0.0 {
        (game.phase_deadline - now_secs()).round().max(0.0) as i64
    } else {
        0
    }
}

pub fn phase_expired(game: &BunkerGame) -> bool {
    if game.is_paused {
        return false;
    }
    game.phase_deadline > 0.0 && now_secs() >= game.phase_deadline
}

pub fn toggle_pause(game: &mut BunkerGame) -> (bool, String) {
    if !game.phase.in_game() {
        return (false, "Пауза возможна только во время игры.".to_string());
    }
    if game.is_paused {
        game.phase_deadline = now_secs() + (game.paused_seconds_left as f64);
        game.is_paused = false;
        game.push_event("▶️ <b>Организатор снял игру с паузы</b>");
        (true, "▶️ Игра снята с паузы.".to_string())
    } else {
        game.paused_seconds_left = seconds_left(game);
        game.is_paused = true;
        game.push_event("⏸ <b>Организатор поставил игру на паузу</b>");
        (true, "⏸ Игра поставлена на паузу.".to_string())
    }
}

pub fn force_next_phase(game: &mut BunkerGame) -> (bool, String) {
    if !game.phase.in_game() {
        return (false, "Переход возможен только во время игры.".to_string());
    }
    if game.is_paused {
        game.is_paused = false;
    }
    game.phase_deadline = now_secs() - 1.0;
    game.push_event("⏩ <b>Организатор досрочно переключил фазу</b>");
    (true, "⏩ Переход к следующей фазе.".to_string())
}

pub fn reveals_allowed(game: &BunkerGame) -> usize {
    if game.current_round == 1 {
        game.settings.reveals_first_round
    } else {
        game.settings.reveals_per_round
    }
}

pub fn player_reveal_done(game: &BunkerGame, player: &BunkerPlayer) -> bool {
    if !player.alive || player.no_reveal_choice || player.hidden_cards().is_empty() {
        return true;
    }
    player.reveals_this_round >= reveals_allowed(game)
}

pub fn check_reveal_complete(game: &BunkerGame) -> bool {
    let alive = game.alive_players();
    !alive.is_empty() && alive.iter().all(|p| player_reveal_done(game, p))
}

pub fn discussion_complete(game: &BunkerGame) -> bool {
    let alive = game.alive_players();
    !alive.is_empty() && alive.iter().all(|p| p.has_skipped)
}

pub fn check_voting_complete(game: &BunkerGame) -> bool {
    let alive_ids: HashSet<i64> = game.alive_players().into_iter().map(|p| p.user_id).collect();
    !alive_ids.is_empty() && alive_ids.iter().all(|id| game.votes.contains_key(id))
}

pub fn phase_complete(game: &BunkerGame) -> bool {
    if game.phase == Phase::Reveal {
        return check_reveal_complete(game);
    }
    if game.phase == Phase::Discussion {
        return discussion_complete(game);
    }
    if game.phase.is_voting() {
        return check_voting_complete(game);
    }
    false
}

pub fn start_game_engine(game: &mut BunkerGame) -> (bool, String) {
    if game.phase != Phase::Lobby {
        return (false, "Игра уже запущена.".to_string());
    }
    let count = game.players.len();
    if count < MIN_PLAYERS {
        return (false, format!("Нужно минимум {MIN_PLAYERS} игрока."));
    }
    let hands = deal_hands(count);
    let specials = if game.settings.use_special_cards {
        deal_special_cards(count)
    } else {
        vec![None; count]
    };
    if hands.len() < count {
        return (false, "Ошибка раздачи карт.".to_string());
    }

    game.scenario = {
        let mut rng = rand::thread_rng();
        SCENARIOS.choose(&mut rng).cloned()
    };
    game.capacity = calculate_bunker_capacity(count).min(count - 1).max(1);
    game.total_rounds = (count - game.capacity).max(1);
    game.current_round = 1;
    game.consecutive_no_reveals = 0;
    game.clear_events();

    let ordered_ids: Vec<i64> = game.ordered_players().into_iter().map(|p| p.user_id).collect();
    for (idx, (uid, (hand, sc))) in ordered_ids
        .into_iter()
        .zip(hands.into_iter().zip(specials.into_iter()))
        .enumerate()
    {
        if let Some(p) = game.players.get_mut(&uid) {
            p.seat = idx + 1;
            p.cards = hand;
            p.special_card = sc;
            p.alive = true;
            p.reset_round_state();
        }
    }
    game.reset_round_state();
    set_phase(game, Phase::Intro, None);
    (true, "Игра началась!".to_string())
}

pub fn cancel_game(game: &mut BunkerGame) {
    set_phase(game, Phase::Finished, Some(0));
}

pub fn finish_game(game: &mut BunkerGame) {
    set_phase(game, Phase::Finished, Some(0));
}

pub fn reveal_player_card(
    game: &mut BunkerGame,
    user_id: i64,
    cat_id: &str,
) -> (bool, String, String) {
    if game.phase != Phase::Reveal {
        return (false, "Сейчас не фаза раскрытия.".into(), String::new());
    }
    let limit = reveals_allowed(game);
    let Some(p) = game.players.get_mut(&user_id) else {
        return (false, "Вы не раскрываете карты.".into(), String::new());
    };
    if !p.alive {
        return (false, "Вы не раскрываете карты.".into(), String::new());
    }
    if p.reveals_this_round >= limit {
        return (
            false,
            format!("В этом раунде вы уже раскрыли {limit}."),
            String::new(),
        );
    }
    let p_safe = p.safe_name();
    let Some(card) = p.card_by_cat_mut(cat_id) else {
        return (false, "Карта не найдена.".into(), String::new());
    };
    if card.revealed {
        return (false, "Эта карта уже раскрыта.".into(), String::new());
    }
    card.revealed = true;
    let icon = card.icon;
    let c_name = card.category_name;
    let c_val_short = shorten(&card.value, 42);
    p.reveals_this_round += 1;
    p.no_reveal_choice = false;
    let left = limit.saturating_sub(p.reveals_this_round);
    let event = format!("🔓 <b>{p_safe}</b> → {icon} {}", escape_html(&c_val_short));
    let tail = if left > 0 {
        format!(" Осталось: {left}.")
    } else {
        " Ход сделан.".to_string()
    };
    (true, format!("Открыто: {icon} {c_name}.{tail}"), event)
}

pub fn declare_no_reveal(game: &mut BunkerGame, user_id: i64) -> (bool, String, String) {
    if game.phase != Phase::Reveal {
        return (false, "Сейчас не фаза раскрытия.".into(), String::new());
    }
    if !game.settings.allow_no_reveal {
        return (
            false,
            "Организатор запретил скрывать карты.".into(),
            String::new(),
        );
    }
    let Some(p) = game.players.get_mut(&user_id) else {
        return (false, "Вы не участвуете в раскрытии.".into(), String::new());
    };
    if !p.alive {
        return (false, "Вы не участвуете в раскрытии.".into(), String::new());
    }
    if p.reveals_this_round > 0 {
        return (
            false,
            "Вы уже раскрыли карту в этом раунде.".into(),
            String::new(),
        );
    }
    if p.no_reveal_choice {
        return (false, "Вы уже сделали этот выбор.".into(), String::new());
    }
    p.no_reveal_choice = true;
    let sname = p.safe_name();
    (
        true,
        "Хорошо, вы ничего не открываете.".into(),
        format!("🙈 <b>{sname}</b> ничего не открыл(а)"),
    )
}

pub fn auto_close_reveal(game: &mut BunkerGame) -> usize {
    let ids: Vec<i64> = game.alive_players().into_iter().map(|p| p.user_id).collect();
    let mut late = 0;
    for uid in ids {
        let done = game.players.get(&uid).is_some_and(|p| player_reveal_done(game, p));
        if !done {
            if let Some(p) = game.players.get_mut(&uid) {
                p.no_reveal_choice = true;
                late += 1;
            }
        }
    }
    late
}

pub fn register_skip(game: &mut BunkerGame, user_id: i64) -> (bool, String) {
    if game.phase != Phase::Discussion {
        return (false, "Сейчас нет обсуждения.".to_string());
    }
    let Some(p) = game.players.get_mut(&user_id) else {
        return (false, "Вы не участвуете в обсуждении.".to_string());
    };
    if !p.alive {
        return (false, "Вы не участвуете в обсуждении.".to_string());
    }
    if p.has_skipped {
        return (false, "Вы уже готовы.".to_string());
    }
    p.has_skipped = true;
    game.touch();
    let alive = game.alive_players();
    let ready = alive.iter().filter(|x| x.has_skipped).count();
    (true, format!("Готовы: {ready}/{}", alive.len()))
}

pub fn allowed_targets(game: &BunkerGame, voter_id: i64) -> Vec<i64> {
    let Some(voter) = game.players.get(&voter_id) else {
        return Vec::new();
    };
    if !voter.alive || !game.phase.is_voting() {
        return Vec::new();
    }
    let mut targets: Vec<i64> = game
        .alive_players()
        .into_iter()
        .filter(|p| p.user_id != voter_id && !p.shielded)
        .map(|p| p.user_id)
        .collect();
    if game.phase == Phase::Tiebreak {
        if !game.tie_candidates.is_empty() {
            let allow: HashSet<i64> = game.tie_candidates.iter().copied().collect();
            return targets.into_iter().filter(|t| allow.contains(t)).collect();
        }
        return targets;
    }
    targets.push(0);
    targets
}

pub fn cast_vote(game: &mut BunkerGame, voter_id: i64, target_id: i64) -> (bool, String, String) {
    if !game.phase.is_voting() {
        return (false, "Сейчас не голосование.".into(), String::new());
    }
    let Some(voter) = game.players.get(&voter_id) else {
        return (false, "Вы не голосуете.".into(), String::new());
    };
    if !voter.alive {
        return (false, "Вы не голосуете.".into(), String::new());
    }
    if game.votes.contains_key(&voter_id) {
        return (false, "Вы уже проголосовали.".into(), String::new());
    }
    if !allowed_targets(game, voter_id).contains(&target_id) {
        return (false, "Такую цель выбрать нельзя.".into(), String::new());
    }
    let voter_safe = voter.safe_name();
    let target_name = if target_id == 0 {
        "«Никого не изгонять»".to_string()
    } else {
        game.players[&target_id].name.clone()
    };
    if let Some(v) = game.players.get_mut(&voter_id) {
        v.voted_for = Some(target_id);
    }
    game.votes.insert(voter_id, target_id);
    game.touch();
    let event = if game.settings.open_votes {
        format!("🗳 <b>{voter_safe}</b> → {}", escape_html(&shorten(&target_name, 24)))
    } else {
        String::new()
    };
    (true, format!("Голос за {target_name} принят."), event)
}

pub fn tally_votes(game: &BunkerGame) -> BTreeMap<i64, f64> {
    let mut tally: BTreeMap<i64, f64> = BTreeMap::new();
    for (&voter_id, &target_id) in &game.votes {
        let Some(voter) = game.players.get(&voter_id) else {
            continue;
        };
        if !voter.alive {
            continue;
        }
        let w = voter.vote_weight.max(0.0);
        if target_id == 0 {
            *tally.entry(0).or_insert(0.0) += w;
            continue;
        }
        let Some(t) = game.players.get(&target_id) else {
            continue;
        };
        if !t.alive || t.shielded {
            continue;
        }
        *tally.entry(target_id).or_insert(0.0) += w;
    }
    tally
}

pub fn process_voting_results(game: &mut BunkerGame) -> (Option<i64>, bool, String) {
    let tally = tally_votes(game);
    if tally.is_empty() {
        let pool: Vec<i64> = game
            .alive_players()
            .into_iter()
            .filter(|p| !p.shielded)
            .map(|p| p.user_id)
            .collect();
        if pool.is_empty() {
            return (None, false, "⛔ Изгонять некого — раунд без изгнаний.".into());
        }
        let picked = *pool.choose(&mut rand::thread_rng()).unwrap();
        return (Some(picked), false, "⚠️ Никто не голосовал — решил жребий.".into());
    }

    let top = tally.values().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut ties: Vec<i64> = tally
        .iter()
        .filter(|&(_, v)| (*v - top).abs() < 1e-6)
        .map(|(&t, _)| t)
        .collect();
    if ties == vec![0] {
        return (None, false, "⛔ Большинство: «никого не изгонять».".into());
    }
    ties.retain(|&t| t != 0);
    if ties.is_empty() {
        return (None, false, "⛔ Большинство: «никого не изгонять».".into());
    }
    if ties.len() > 1 {
        if game.phase == Phase::Tiebreak || game.tie_attempts >= 1 {
            let picked = *ties.choose(&mut rand::thread_rng()).unwrap();
            return (Some(picked), false, "⚖️ Повторная ничья — решил жребий.".into());
        }
        game.tie_candidates = ties.clone();
        game.tie_attempts += 1;
        let names: Vec<String> = ties
            .iter()
            .filter_map(|t| game.players.get(t).map(|p| format!("<b>{}</b>", p.safe_name())))
            .collect();
        return (None, true, format!("⚖️ Ничья: {}", names.join(", ")));
    }
    (Some(ties[0]), false, String::new())
}

pub fn start_tiebreak(game: &mut BunkerGame) {
    game.votes.clear();
    for p in game.players.values_mut() {
        p.voted_for = None;
    }
    set_phase(game, Phase::Tiebreak, None);
}

pub fn kick_player_from_game(game: &mut BunkerGame, kicked_id: i64) -> String {
    let Some(p) = game.players.get_mut(&kicked_id) else {
        return String::new();
    };
    if !p.alive {
        return String::new();
    }
    p.alive = false;
    p.shielded = false;
    for c in &mut p.cards {
        c.revealed = true;
    }
    let summary: Vec<String> = p
        .cards
        .iter()
        .map(|c| format!("{}{}", c.icon, escape_html(&shorten(&c.value, 30))))
        .collect();
    let sc_info = p
        .special_card
        .as_ref()
        .map(|s| format!(" · ✨{}{}", s.icon, escape_html(s.name)))
        .unwrap_or_default();
    format!(
        "💀 Изгнан(а) <b>{}</b>:\n<i>{}{sc_info}</i>",
        p.safe_name(),
        summary.join(" · ")
    )
}

pub fn advance_round(game: &mut BunkerGame) -> bool {
    let revealed: usize = game
        .alive_players()
        .into_iter()
        .map(|p| p.reveals_this_round)
        .sum();
    if revealed == 0 {
        game.consecutive_no_reveals += 1;
    } else {
        game.consecutive_no_reveals = 0;
    }
    game.reset_round_state();
    game.clear_events();

    if game.alive_count() <= game.capacity
        || game.current_round >= game.total_rounds
        || game.consecutive_no_reveals >= 3
        || game.alive_count() <= 1
    {
        set_phase(game, Phase::Epilogue, Some(0));
        return false;
    }
    game.current_round += 1;
    set_phase(game, Phase::Reveal, None);
    true
}

pub fn special_target_kind(card_id: &str) -> Option<&'static str> {
    match card_id {
        "inspect" => Some("player"),
        "force_reveal" => Some("category"),
        _ => None,
    }
}

pub fn can_use_special(game: &BunkerGame, player: &BunkerPlayer) -> bool {
    game.settings.use_special_cards
        && player.alive
        && player.special_card.as_ref().is_some_and(|s| !s.used)
        && matches!(
            game.phase,
            Phase::Reveal | Phase::Discussion | Phase::Voting | Phase::Tiebreak
        )
}

pub fn force_reveal_categories(game: &BunkerGame) -> Vec<&'static str> {
    let mut out = Vec::new();
    for &(cid, _, _) in CATEGORIES {
        if game
            .alive_players()
            .into_iter()
            .any(|p| p.card_by_cat(cid).is_some_and(|c| !c.revealed))
        {
            out.push(cid);
        }
    }
    out
}

pub fn use_special_card(
    game: &mut BunkerGame,
    user_id: i64,
    arg: &str,
) -> (bool, String, String) {
    let Some(p) = game.players.get(&user_id) else {
        return (false, "Вы не в игре.".into(), String::new());
    };
    if !can_use_special(game, p) {
        return (false, "Сейчас спецкарту использовать нельзя.".into(), String::new());
    }
    let sc_id = p.special_card.as_ref().unwrap().id;
    let p_safe = p.safe_name();
    if special_target_kind(sc_id).is_some() && arg.is_empty() {
        return (false, "Нужно выбрать цель.".into(), String::new());
    }

    let (priv_msg, event) = match sc_id {
        "immunity" => {
            game.players.get_mut(&user_id).unwrap().shielded = true;
            (
                "🛡 В этом раунде вас нельзя изгнать.".to_string(),
                format!("🛡 <b>{p_safe}</b> под защитой"),
            )
        }
        "double_vote" => {
            if game.votes.contains_key(&user_id) {
                return (false, "Вы уже проголосовали.".into(), String::new());
            }
            game.players.get_mut(&user_id).unwrap().vote_weight = 2.0;
            (
                "⚖️ Ваш голос весит 2.".to_string(),
                format!("⚖️ <b>{p_safe}</b> усилил(а) голос"),
            )
        }
        "heal" => {
            let p_mut = game.players.get_mut(&user_id).unwrap();
            let Some(card) = p_mut.card_by_cat_mut("health") else {
                return (false, "Карты «Здоровье» нет.".into(), String::new());
            };
            card.value = HEALTHY_VALUE.to_string();
            let rev = card.revealed;
            (
                "🩹 Здоровье восстановлено.".to_string(),
                if rev {
                    format!("🩹 <b>{p_safe}</b> теперь здоров(а)")
                } else {
                    format!("🩹 <b>{p_safe}</b> применил(а) аптечку")
                },
            )
        }
        "reroll" => {
            let p_ref = &game.players[&user_id];
            let hidden_cats: Vec<&'static str> =
                p_ref.hidden_cards().into_iter().map(|c| c.category_id).collect();
            if hidden_cats.is_empty() {
                return (false, "Все ваши карты уже раскрыты.".into(), String::new());
            }
            let chosen_cat = *hidden_cats.choose(&mut rand::thread_rng()).unwrap();
            let in_play: HashSet<String> = game
                .players
                .values()
                .filter_map(|pl| pl.card_by_cat(chosen_cat).map(|c| c.value.clone()))
                .collect();
            let new_val = random_value_for(chosen_cat, &in_play);
            let card = game
                .players
                .get_mut(&user_id)
                .unwrap()
                .card_by_cat_mut(chosen_cat)
                .unwrap();
            card.value = new_val.clone();
            let cat_name = card.category_name;
            (
                format!("🔁 Новая карта «{cat_name}»: {new_val}"),
                format!("🔁 <b>{p_safe}</b> сменил(а) одну закрытую карту"),
            )
        }
        "inspect" => {
            let Ok(tid) = arg.parse::<i64>() else {
                return (false, "Игрок не найден.".into(), String::new());
            };
            let Some(target) = game.players.get(&tid) else {
                return (false, "Игрок не найден.".into(), String::new());
            };
            let hidden = target.hidden_cards();
            if hidden.is_empty() || target.user_id == user_id || !target.alive {
                return (false, "У этого игрока нечего смотреть.".into(), String::new());
            }
            let c = *hidden.choose(&mut rand::thread_rng()).unwrap();
            (
                format!(
                    "🔍 Досмотр <b>{}</b>:\n{} <b>{}:</b> {}",
                    target.safe_name(),
                    c.icon,
                    escape_html(c.category_name),
                    escape_html(&c.value)
                ),
                format!("🔍 <b>{p_safe}</b> досмотрел(а) <b>{}</b>", target.safe_name()),
            )
        }
        "force_reveal" => {
            let Some((name, icon)) = category_name_icon(arg) else {
                return (false, "Категория не найдена.".into(), String::new());
            };
            let mut opened = 0;
            for pl in game.players.values_mut() {
                if !pl.alive {
                    continue;
                }
                if let Some(card) = pl.card_by_cat_mut(arg) {
                    if !card.revealed {
                        card.revealed = true;
                        opened += 1;
                    }
                }
            }
            if opened == 0 {
                return (
                    false,
                    "Эта категория уже открыта у всех.".into(),
                    String::new(),
                );
            }
            (
                format!("🔓 Открыто у {opened} игрок(ов): {name}."),
                format!("🔓 <b>{p_safe}</b> вскрыл(а) всем {icon} {}", escape_html(name)),
            )
        }
        _ => return (false, "Эта спецкарта не поддерживается.".into(), String::new()),
    };

    if let Some(sc) = game
        .players
        .get_mut(&user_id)
        .and_then(|p| p.special_card.as_mut())
    {
        sc.used = true;
    }
    game.touch();
    (true, priv_msg, event)
}

pub fn process_bot_actions(game: &mut BunkerGame, max_actions: usize) -> Vec<String> {
    let mut events = Vec::new();
    let mut bot_ids: Vec<i64> = game
        .alive_players()
        .into_iter()
        .filter(|p| p.is_bot)
        .map(|p| p.user_id)
        .collect();
    if bot_ids.is_empty() {
        return events;
    }
    bot_ids.shuffle(&mut rand::thread_rng());

    for bid in bot_ids {
        if events.len() >= max_actions {
            break;
        }
        match game.phase {
            Phase::Reveal => {
                let done = game.players.get(&bid).is_some_and(|p| player_reveal_done(game, p));
                if done {
                    continue;
                }
                let hidden_cat = {
                    let p = &game.players[&bid];
                    let hidden = p.hidden_cards();
                    hidden.choose(&mut rand::thread_rng()).map(|c| c.category_id)
                };
                if let Some(cid) = hidden_cat {
                    let (ok, _, ev) = reveal_player_card(game, bid, cid);
                    if ok && !ev.is_empty() {
                        events.push(ev);
                    }
                }
            }
            Phase::Discussion => {
                let skipped = game.players.get(&bid).is_some_and(|p| p.has_skipped);
                if !skipped {
                    let (ok, _) = register_skip(game, bid);
                    if ok {
                        events.push(String::new());
                    }
                }
            }
            Phase::Voting | Phase::Tiebreak => {
                if game.votes.contains_key(&bid) {
                    continue;
                }
                let all = allowed_targets(game, bid);
                let non_zero: Vec<i64> = all.iter().copied().filter(|&t| t != 0).collect();
                let pool = if non_zero.is_empty() { &all } else { &non_zero };
                if let Some(&tid) = pool.choose(&mut rand::thread_rng()) {
                    let (ok, _, ev) = cast_vote(game, bid, tid);
                    if ok && !ev.is_empty() {
                        events.push(ev);
                    }
                }
            }
            _ => {}
        }
    }
    events.into_iter().filter(|e| !e.is_empty()).collect()
}

pub fn calculate_epilogue(game: &mut BunkerGame) -> String {
    let Some(sc) = game.scenario.clone() else {
        return "📖 Эпилог недоступен: сценарий не выбран.".to_string();
    };
    for p in game.players.values_mut() {
        for c in &mut p.cards {
            c.revealed = true;
        }
    }
    let survivors = game.alive_players();
    let head = format!("📖 <b>ЭПИЛОГ · {}</b>", escape_html(sc.title));
    if survivors.is_empty() {
        return format!("{head}\n💀 Бункер остался пустым — выживших нет.");
    }

    let mut score: i64 = 50;
    let mut strong: Vec<String> = Vec::new();
    let mut weak: Vec<String> = Vec::new();

    let profs = survivors
        .iter()
        .filter_map(|p| p.card_by_cat("profession").map(|c| c.value.as_str()))
        .collect::<Vec<_>>()
        .join(" | ")
        .to_lowercase();

    let key_roles: &[(&str, i64, &[&str])] = &[
        ("медицина", 15, &["хирург", "врач", "медиц", "фельдшер"]),
        ("техника", 15, &["инженер", "сварщик", "механик", "сантехник", "электрик"]),
        ("продовольствие", 10, &["агроном", "фермер", "повар", "охотник"]),
    ];
    for &(label, bonus, keys) in key_roles {
        if keys.iter().any(|k| profs.contains(k)) {
            score += bonus;
            strong.push(label.to_string());
        } else if label != "продовольствие" {
            score -= bonus;
            weak.push(format!("нет {label}"));
        }
    }

    let severe_health = ["диабет", "сердц", "астма", "порок", "туберкул", "рак", "вич", "диализ"];
    let sick: i64 = survivors
        .iter()
        .filter_map(|p| p.card_by_cat("health").map(|c| c.value.to_lowercase()))
        .filter(|v| severe_health.iter().any(|k| v.contains(k)))
        .count() as i64;
    if sick > 0 {
        score -= sick * 8;
        weak.push(format!("тяжелобольных: {sick}"));
    }

    for &(key, m) in sc.weights {
        if let Some((cat_id, needle)) = key.split_once(':') {
            let nl = needle.to_lowercase();
            let hit = survivors.iter().any(|p| {
                p.card_by_cat(cat_id)
                    .is_some_and(|c| c.value.to_lowercase().contains(&nl))
            });
            if hit {
                score += m * 3;
                if m > 0 {
                    strong.push(escape_html(needle));
                } else {
                    weak.push(escape_html(needle));
                }
            }
        }
    }

    if survivors.len() > game.capacity {
        let over = (survivors.len() - game.capacity) as i64;
        score -= over * 10;
        weak.push(format!("перенаселение (+{over})"));
    }

    score = score.clamp(5, 99);
    let status = if score >= 70 {
        "🎉 <b>УСПЕХ!</b> Группа выжила."
    } else {
        "💀 <b>ТРАГЕДИЯ.</b> Двери закрыты."
    };
    let surv_names = survivors
        .iter()
        .map(|p| p.safe_name())
        .collect::<Vec<_>>()
        .join(", ");
    let dead = game.dead_players();
    let dead_names = if dead.is_empty() {
        "нет".to_string()
    } else {
        dead.iter()
            .map(|p| p.safe_name())
            .collect::<Vec<_>>()
            .join(", ")
    };

    let strong_str = if strong.is_empty() {
        "нет".to_string()
    } else {
        strong.join(", ")
    };
    let weak_str = if weak.is_empty() {
        "нет".to_string()
    } else {
        weak.join(", ")
    };

    vec![
        format!("📖 <b>ЭПИЛОГ · {}</b> ({score}%)", escape_html(sc.title)),
        format!("🚪 <b>Выжили:</b> {surv_names}"),
        format!("💀 <b>Изгнаны:</b> {dead_names}"),
        format!("✅ {strong_str}"),
        format!("⚠️ {weak_str}"),
        status.to_string(),
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_bunker_round_lifecycle() {
        let mgr = BunkerManager::new();
        let gid = new_game_id(&mgr, -100123);
        let g_arc = create_new_game(&mgr, gid.clone(), -100123, 1, "Alice".into());
        let mut g = g_arc.try_lock().unwrap();
        assert!(add_player(&mut g, 1, "Alice", "alice", false).0);
        assert!(add_test_bot(&mut g).0);
        assert!(add_test_bot(&mut g).0);
        assert!(cycle_setting(&mut g, "open").0);
        let (started, _) = start_game_engine(&mut g);
        assert!(started);
        assert_eq!(g.phase, Phase::Intro);
        set_phase(&mut g, Phase::Reveal, Some(60));
        let (ok, _, _) = reveal_player_card(&mut g, 1, "profession");
        assert!(ok);
        set_phase(&mut g, Phase::Discussion, Some(30));
        assert!(register_skip(&mut g, 1).0);
        set_phase(&mut g, Phase::Voting, Some(30));
        let targets = allowed_targets(&g, 1);
        assert!(!targets.is_empty());
        assert!(cast_vote(&mut g, 1, targets[0]).0);
        let epi = calculate_epilogue(&mut g);
        assert!(epi.contains("ЭПИЛОГ"));
    }
}
