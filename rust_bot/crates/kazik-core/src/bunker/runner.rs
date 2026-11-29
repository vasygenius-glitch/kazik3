use std::sync::Arc;
use std::time::Duration;

use kazik_db::user_manager::now_secs;
use kazik_tg::{
    BotClient, EditMessageTextParams, InlineKeyboardMarkup, Message, SendMessageParams,
};
use tracing::warn;

use super::engine;
use super::models::{BunkerGame, BunkerManager, Phase, TG_TEXT_LIMIT};
use super::ui;
use crate::state::AppState;

const BOARD_MIN_INTERVAL: f64 = 3.0;

pub async fn get_bot_username(state: &AppState) -> String {
    let mut guard = state.bot_username.lock().await;
    if let Some(ref u) = *guard {
        return u.clone();
    }
    if let Ok(me) = state.bot.get_me().await {
        let uname = me.username.unwrap_or_default();
        *guard = Some(uname.clone());
        return uname;
    }
    String::new()
}

pub async fn safe_send(
    bot: &BotClient,
    chat_id: i64,
    text: &str,
    kb: Option<InlineKeyboardMarkup>,
) -> Option<Message> {
    let trimmed: String = text.chars().take(TG_TEXT_LIMIT).collect();
    match bot
        .send_message(SendMessageParams::new(chat_id, trimmed).markup(kb))
        .await
    {
        Ok(m) => Some(m),
        Err(e) => {
            warn!("bunker safe_send({chat_id}) failed: {e}");
            None
        }
    }
}

pub async fn safe_edit(
    bot: &BotClient,
    chat_id: i64,
    message_id: i64,
    text: &str,
    kb: Option<InlineKeyboardMarkup>,
) -> bool {
    let trimmed: String = text.chars().take(TG_TEXT_LIMIT).collect();
    match bot
        .edit_message_text(EditMessageTextParams::new(chat_id, message_id, trimmed).markup(kb))
        .await
    {
        Ok(_) => true,
        Err(e) => {
            let s = e.to_string().to_lowercase();
            s.contains("not modified")
        }
    }
}

pub async fn post_board(state: &AppState, game: &mut BunkerGame) {
    let text = ui::format_board_text(game);
    let uname = get_bot_username(state).await;
    let kb = ui::get_board_keyboard(game, &uname);
    if let Some(old_mid) = game.board_message_id {
        let _ = safe_edit(
            &state.bot,
            game.chat_id,
            old_mid,
            "☢️ <i>Табло перенесено ниже 👇</i>",
            None,
        )
        .await;
    }
    if let Some(msg) = safe_send(&state.bot, game.chat_id, &text, kb).await {
        game.board_message_id = Some(msg.message_id);
        game.board_signature = text;
        game.board_edited_at = now_secs();
    }
}

pub async fn render_board(state: &AppState, game: &mut BunkerGame, force: bool) {
    let text = ui::format_board_text(game);
    if !force {
        if text == game.board_signature {
            return;
        }
        if now_secs() - game.board_edited_at < BOARD_MIN_INTERVAL {
            return;
        }
    }
    let Some(mid) = game.board_message_id else {
        post_board(state, game).await;
        return;
    };
    let uname = get_bot_username(state).await;
    let kb = ui::get_board_keyboard(game, &uname);
    if safe_edit(&state.bot, game.chat_id, mid, &text, kb).await {
        game.board_signature = text;
        game.board_edited_at = now_secs();
    } else {
        game.board_message_id = None;
        post_board(state, game).await;
    }
}

pub async fn dm(
    bot: &BotClient,
    game: &mut BunkerGame,
    user_id: i64,
    text: &str,
    kb: Option<InlineKeyboardMarkup>,
    fresh: bool,
) -> bool {
    let (is_bot, prompt_mid, prompt_sig) = {
        let Some(p) = game.players.get(&user_id) else {
            return false;
        };
        (p.is_bot, p.prompt_message_id, p.prompt_signature.clone())
    };
    if is_bot {
        return false;
    }
    let sig = format!("{text}{}", serde_json::to_string(&kb).unwrap_or_default());
    if !fresh && prompt_mid.is_some() && sig == prompt_sig {
        return true;
    }
    if !fresh {
        if let Some(mid) = prompt_mid {
            if safe_edit(bot, user_id, mid, text, kb.clone()).await {
                if let Some(p) = game.players.get_mut(&user_id) {
                    p.prompt_signature = sig;
                    p.dm_available = true;
                }
                return true;
            }
        }
    }
    if let Some(msg) = safe_send(bot, user_id, text, kb).await {
        if let Some(p) = game.players.get_mut(&user_id) {
            p.prompt_message_id = Some(msg.message_id);
            p.prompt_signature = sig;
            p.dm_available = true;
        }
        return true;
    }
    if let Some(p) = game.players.get_mut(&user_id) {
        p.dm_available = false;
    }
    false
}

pub async fn send_dossier(bot: &BotClient, game: &mut BunkerGame, user_id: i64) -> bool {
    let (text, kb, dossier_mid) = {
        let Some(p) = game.players.get(&user_id) else {
            return false;
        };
        (
            ui::format_dossier_text(game, p),
            ui::get_dossier_keyboard(game, p),
            p.dossier_message_id,
        )
    };
    if let Some(mid) = dossier_mid {
        if safe_edit(bot, user_id, mid, &text, Some(kb.clone())).await {
            if let Some(p) = game.players.get_mut(&user_id) {
                p.dm_available = true;
            }
            return true;
        }
    }
    if let Some(msg) = safe_send(bot, user_id, &text, Some(kb)).await {
        if let Some(p) = game.players.get_mut(&user_id) {
            p.dossier_message_id = Some(msg.message_id);
            p.dm_available = true;
        }
        return true;
    }
    if let Some(p) = game.players.get_mut(&user_id) {
        p.dm_available = false;
    }
    false
}

pub async fn warn_closed_dms(state: &AppState, game: &mut BunkerGame) {
    let lost_ids: Vec<i64> = game
        .alive_players()
        .into_iter()
        .filter(|p| !p.is_bot && !p.dm_available && !p.dm_warned)
        .map(|p| p.user_id)
        .collect();
    if lost_ids.is_empty() {
        return;
    }
    let mut mentions = Vec::new();
    for uid in lost_ids {
        if let Some(p) = game.players.get_mut(&uid) {
            p.dm_warned = true;
            mentions.push(p.mention());
        }
    }
    let uname = get_bot_username(state).await;
    let link_html = if uname.is_empty() {
        String::new()
    } else {
        format!("\n<a href=\"{}\">Нажмите здесь</a>", ui::deep_link(&uname, &game.game_id))
    };
    let _ = safe_send(
        &state.bot,
        game.chat_id,
        &format!(
            "📩 {} — откройте ЛС бота, иначе не получите карты.{link_html}",
            mentions.join(", ")
        ),
        None,
    )
    .await;
}

pub async fn broadcast_prompts(state: &AppState, game: &mut BunkerGame) {
    let alive_ids: Vec<i64> = game.alive_players().into_iter().map(|p| p.user_id).collect();
    for uid in alive_ids {
        let prompt = game
            .players
            .get(&uid)
            .and_then(|p| ui::prompt_for(game, p));
        if let Some((text, kb)) = prompt {
            let _ = dm(&state.bot, game, uid, &text, kb, false).await;
        }
    }
    warn_closed_dms(state, game).await;
}

pub async fn start_game_flow(state: Arc<AppState>, game_id: &str) {
    let Some(g_arc) = engine::get_game(&state.bunker, game_id) else {
        return;
    };
    {
        let mut game = g_arc.lock().await;
        let intro = ui::format_intro_text(&game);
        game.push_event(intro);
        post_board(&state, &mut game).await;
        let human_ids: Vec<i64> = game
            .ordered_players()
            .into_iter()
            .filter(|p| !p.is_bot)
            .map(|p| p.user_id)
            .collect();
        for uid in human_ids {
            let _ = send_dossier(&state.bot, &mut game, uid).await;
        }
        warn_closed_dms(&state, &mut game).await;
    }
    ensure_timer(state, game_id);
}

pub fn cancel_timer(mgr: &BunkerManager, game_id: &str) {
    if let Some((_, ah)) = mgr.timers.remove(game_id) {
        ah.abort();
    }
}

pub fn ensure_timer(state: Arc<AppState>, game_id: &str) {
    if state.bunker.timers.contains_key(game_id) {
        return;
    }
    let gid = game_id.to_string();
    let st = Arc::clone(&state);
    let gid_inner = gid.clone();
    let handle = tokio::spawn(async move {
        let fast = std::env::var("KAZIK_FAST_ANIM").as_deref() == Ok("1");
        let tick = if fast {
            Duration::from_millis(120)
        } else {
            Duration::from_secs(1)
        };
        let bot_delay = if fast { 0.05 } else { 1.5 };

        loop {
            tokio::time::sleep(tick).await;
            let Some(g_arc) = engine::get_game(&st.bunker, &gid_inner) else {
                st.bunker.timers.remove(&gid_inner);
                return;
            };
            let mut game = g_arc.lock().await;
            if game.phase.is_over() || game.phase == Phase::Lobby {
                st.bunker.timers.remove(&gid_inner);
                return;
            }
            if now_secs() - game.phase_started_at > bot_delay {
                for ev in engine::process_bot_actions(&mut game, 1) {
                    game.push_event(ev);
                }
            }
            if engine::phase_complete(&game) || engine::phase_expired(&game) {
                advance_phase(&st, &mut game).await;
                if game.phase.is_over() {
                    st.bunker.timers.remove(&gid_inner);
                    return;
                }
            } else {
                render_board(&st, &mut game, false).await;
            }
        }
    });
    state.bunker.timers.insert(gid, handle.abort_handle());
}

async fn announce(state: &AppState, game: &BunkerGame, text: &str) {
    if game.settings.phase_pings {
        let _ = safe_send(&state.bot, game.chat_id, text, None).await;
    }
}

pub async fn advance_phase(state: &AppState, game: &mut BunkerGame) {
    match game.phase {
        Phase::Intro => {
            engine::set_phase(game, Phase::Reveal, None);
            game.clear_events();
            announce(state, game, &format!("🔓 Раунд {}: раскрытие карт в ЛС.", game.current_round)).await;
            broadcast_prompts(state, game).await;
            render_board(state, game, true).await;
        }
        Phase::Reveal => {
            let late = engine::auto_close_reveal(game);
            if late > 0 {
                game.push_event(format!("⌛ Не успели определиться: {late}"));
            }
            engine::set_phase(game, Phase::Discussion, None);
            announce(
                state,
                game,
                &format!("💬 Обсуждение — {}.", ui::fmt_timer(game.settings.discussion_seconds)),
            )
            .await;
            broadcast_prompts(state, game).await;
            render_board(state, game, true).await;
        }
        Phase::Discussion => {
            engine::set_phase(game, Phase::Voting, None);
            announce(state, game, "🗳 Голосование в ЛС бота.").await;
            broadcast_prompts(state, game).await;
            render_board(state, game, true).await;
        }
        p if p.is_voting() => {
            resolve_votes(state, game).await;
        }
        _ => {}
    }
}

async fn resolve_votes(state: &AppState, game: &mut BunkerGame) {
    let (kicked_id, tie, comment) = engine::process_voting_results(game);
    if tie {
        engine::start_tiebreak(game);
        game.push_event(comment);
        render_board(state, game, true).await;
        broadcast_prompts(state, game).await;
        return;
    }

    let mut parts = vec![format!("📊 <b>Итоги раунда {}</b>", game.current_round)];
    if game.settings.open_votes && !game.votes.is_empty() {
        for (&voter_id, &target_id) in &game.votes {
            if let Some(v) = game.players.get(&voter_id) {
                let tname = if target_id == 0 {
                    "никого"
                } else {
                    game.players
                        .get(&target_id)
                        .map(|p| p.name.as_str())
                        .unwrap_or("?")
                };
                parts.push(format!("• {} → {tname}", v.safe_name()));
            }
        }
    }
    if !comment.is_empty() {
        parts.push(comment);
    }
    if let Some(kid) = kicked_id {
        let kicked_txt = engine::kick_player_from_game(game, kid);
        if !kicked_txt.is_empty() {
            parts.push(kicked_txt);
        }
    }
    let going_on = engine::advance_round(game);
    if going_on {
        parts.push(format!(
            "\n🔁 <b>Раунд {}</b> — открывайте карты в ЛС.",
            game.current_round
        ));
    }
    let msg_txt = parts
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let _ = safe_send(&state.bot, game.chat_id, &msg_txt, None).await;
    render_board(state, game, true).await;
    if going_on {
        broadcast_prompts(state, game).await;
    } else {
        finish_game_flow(state, game).await;
    }
}

async fn finish_game_flow(state: &AppState, game: &mut BunkerGame) {
    let epilogue = engine::calculate_epilogue(game);
    let _ = safe_send(&state.bot, game.chat_id, &epilogue, None).await;
    engine::finish_game(game);
    game.push_event("🧹 <b>Автоочистка через 30 секунд…</b>");
    render_board(state, game, true).await;

    let humans: Vec<(i64, Option<i64>)> = game
        .players
        .values()
        .filter(|p| !p.is_bot)
        .map(|p| (p.user_id, p.prompt_message_id))
        .collect();
    for (uid, pmid) in humans {
        if let Some(mid) = pmid {
            let _ = safe_edit(&state.bot, uid, mid, "🏁 Партия завершена. Спасибо за игру!", None).await;
        }
    }
    cancel_timer(&state.bunker, &game.game_id);

    let bmgr = Arc::clone(&state.bunker);
    let bot = Arc::clone(&state.bot);
    let gid = game.game_id.clone();
    tokio::spawn(async move {
        let secs = if std::env::var("KAZIK_FAST_ANIM").as_deref() == Ok("1") {
            2
        } else {
            30
        };
        tokio::time::sleep(Duration::from_secs(secs)).await;
        if let Some(g_arc) = engine::get_game(&bmgr, &gid) {
            let g = g_arc.lock().await;
            if let Some(bmid) = g.board_message_id {
                let _ = safe_edit(
                    &bot,
                    g.chat_id,
                    bmid,
                    "🏁 <b>Партия «Бункер» завершена.</b>\n<i>Игровые данные автоматически очищены.</i>",
                    None,
                )
                .await;
            }
        }
        engine::drop_game(&bmgr, &gid);
    });
}
