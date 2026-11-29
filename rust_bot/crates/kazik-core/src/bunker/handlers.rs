use std::sync::Arc;

use bytes::Bytes;
use kazik_tg::{BotClient, CallbackQuery, Message, SendMessageParams};

use super::engine;
use super::models::{BunkerGame, Phase};
use super::runner;
use super::ui;
use crate::chart_render::render_bunker_dossier_png;
use crate::state::AppState;

fn is_creator(state: &AppState, user_id: i64) -> bool {
    user_id == state.config.creator_id || state.config.creator_ids.contains(&user_id)
}

fn can_manage(state: &AppState, game: &BunkerGame, user_id: i64) -> bool {
    user_id == game.host_id || is_creator(state, user_id)
}

async fn refresh_lobby(state: &AppState, game: &BunkerGame) {
    let Some(lmid) = game.lobby_message_id else {
        return;
    };
    let uname = runner::get_bot_username(state).await;
    let show_bots = is_creator(state, game.host_id);
    let _ = runner::safe_edit(
        &state.bot,
        game.chat_id,
        lmid,
        &ui::format_lobby_text(game),
        Some(ui::get_lobby_keyboard(game, &uname, show_bots)),
    )
    .await;
}

pub async fn cmd_bunker_stop(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let Some(g_arc) = engine::get_game_by_chat(&state.bunker, chat_id).await else {
        let _ = bot.send_html(chat_id, "❌ Активной игры нет.").await;
        return;
    };
    let gid = {
        let mut game = g_arc.lock().await;
        if !can_manage(state, &game, user.id) {
            let _ = bot
                .send_html(chat_id, "❌ Остановить может только организатор.")
                .await;
            return;
        }
        runner::cancel_timer(&state.bunker, &game.game_id);
        engine::cancel_game(&mut game);
        if let Some(lmid) = game.lobby_message_id {
            let _ = runner::safe_edit(
                bot,
                game.chat_id,
                lmid,
                "🚪 Лобби закрыто (игра остановлена).",
                None,
            )
            .await;
        }
        if let Some(bmid) = game.board_message_id {
            let _ = runner::safe_edit(bot, game.chat_id, bmid, "🚫 Партия «Бункер» остановлена.", None)
                .await;
        }
        game.game_id.clone()
    };
    engine::drop_game(&state.bunker, &gid);
    let _ = bot.send_html(chat_id, "🚫 Партия «Бункер» остановлена.").await;
}

pub async fn cmd_bunker_create(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(user) = &message.from else { return };
    if message.chat.is_private() {
        let _ = bot
            .send_html(
                message.chat.id,
                "☢️ «Бункер» — групповая игра. Добавьте меня в чат и напишите там /bunker.",
            )
            .await;
        return;
    }

    let chat_id = message.chat.id;
    let create_lock = state
        .bunker
        .create_locks
        .entry(chat_id)
        .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
        .clone();
    let _create_guard = create_lock.lock().await;

    if let Some(existing_arc) = engine::get_game_by_chat(&state.bunker, chat_id).await {
        drop(_create_guard);
        let mut game = existing_arc.lock().await;
        if game.phase == Phase::Lobby {
            refresh_lobby(state, &game).await;
            let _ = bot
                .send_html(chat_id, "⚠️ Лобби уже открыто (см. сообщение выше).")
                .await;
            return;
        }
        runner::post_board(state, &mut game).await;
        let _ = bot
            .send_html(chat_id, "⚠️ Партия уже идёт. Остановить: /bunker_stop")
            .await;
        return;
    }

    let host_name = user.full_name();
    let gid = engine::new_game_id(&state.bunker, chat_id);
    let g_arc = engine::create_new_game(&state.bunker, gid, chat_id, user.id, host_name.clone());
    drop(_create_guard);
    let (lobby_txt, lobby_kb) = {
        let mut game = g_arc.lock().await;
        engine::add_player(
            &mut game,
            user.id,
            &host_name,
            user.username.as_deref().unwrap_or(""),
            false,
        );
        let uname = runner::get_bot_username(state).await;
        let show_bots = is_creator(state, game.host_id);
        (
            ui::format_lobby_text(&game),
            ui::get_lobby_keyboard(&game, &uname, show_bots),
        )
    };
    if let Ok(sent) = bot
        .send_message(SendMessageParams::new(chat_id, lobby_txt).markup(Some(lobby_kb)))
        .await
    {
        g_arc.lock().await.lobby_message_id = Some(sent.message_id);
    }
}

pub async fn cmd_bunker_board(state: &AppState, bot: &BotClient, message: &Message) {
    let chat_id = message.chat.id;
    let Some(g_arc) = engine::get_game_by_chat(&state.bunker, chat_id).await else {
        let _ = bot.send_html(chat_id, "❌ Идущей партии нет.").await;
        return;
    };
    let mut game = g_arc.lock().await;
    if game.phase == Phase::Lobby {
        let _ = bot.send_html(chat_id, "❌ Идущей партии нет.").await;
        return;
    }
    runner::post_board(state, &mut game).await;
}

pub async fn try_start_deeplink(
    state: &AppState,
    bot: &BotClient,
    message: &Message,
    raw_args: &str,
) -> bool {
    if !message.chat.is_private() {
        return false;
    }
    let Some(user) = &message.from else {
        return false;
    };
    let payload = raw_args.trim();
    let g_arc = if payload.starts_with('b') {
        engine::get_game(&state.bunker, payload)
    } else {
        None
    };
    let g_arc = match g_arc {
        Some(g) => Some(g),
        None if payload.is_empty() || payload.starts_with('b') => {
            engine::find_player_game(&state.bunker, user.id).await
        }
        None => None,
    };
    let Some(g_arc) = g_arc else {
        return false;
    };

    let mut game = g_arc.lock().await;
    let is_lobby = game.phase == Phase::Lobby;
    let empty_cards = {
        let Some(p) = game.players.get_mut(&user.id) else {
            let _ = bot
                .send_html(
                    message.chat.id,
                    "❌ Вас нет в этой партии — нажмите «✅ Вступить» в чате.",
                )
                .await;
            return true;
        };
        p.dm_available = true;
        p.dm_warned = false;
        p.cards.is_empty()
    };
    if is_lobby || empty_cards {
        let _ = bot
            .send_html(
                message.chat.id,
                "✅ <b>ЛС открыто.</b> Как только организатор нажмёт «🚀 НАЧАТЬ», сюда придёт личное дело.",
            )
            .await;
        return true;
    }
    let _ = runner::send_dossier(bot, &mut game, user.id).await;
    let prompt = game
        .players
        .get(&user.id)
        .and_then(|pl| ui::prompt_for(&game, pl));
    if let Some((text, kb)) = prompt {
        let _ = runner::dm(bot, &mut game, user.id, &text, kb, true).await;
    }
    true
}

async fn open_in_dm(
    state: &AppState,
    cb: &CallbackQuery,
    game: &mut BunkerGame,
    user_id: i64,
    text: &str,
    kb: Option<kazik_tg::InlineKeyboardMarkup>,
) {
    let is_private = cb
        .message
        .as_ref()
        .is_some_and(|m| m.chat.is_private());
    if is_private {
        if let (Some(p), Some(msg)) = (game.players.get_mut(&user_id), &cb.message) {
            p.prompt_message_id = Some(msg.message_id);
        }
        let _ = runner::dm(&state.bot, game, user_id, text, kb, false).await;
        let _ = state.bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    if runner::dm(&state.bot, game, user_id, text, kb, true).await {
        let _ = state
            .bot
            .answer_callback_query(&cb.id, Some("📩 Меню отправлено в ЛС!"), false)
            .await;
        return;
    }
    let uname = runner::get_bot_username(state).await;
    let _ = state
        .bot
        .answer_callback_query(
            &cb.id,
            Some(&format!("❌ Сначала откройте ЛС: t.me/{uname}?start={}", game.game_id)),
            true,
        )
        .await;
}

pub async fn handle_bunker_callback(state: &Arc<AppState>, bot: &BotClient, cb: &CallbackQuery) {
    let raw = cb.data.as_deref().unwrap_or("");
    let Some((action, gid, extra)) = ui::parse_cb(raw) else {
        return;
    };
    let Some(g_arc) = engine::get_game(&state.bunker, gid) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Игра не найдена."), true)
            .await;
        return;
    };
    let user_id = cb.from.id;
    let full_name = cb.from.full_name();
    let username = cb.from.username.as_deref().unwrap_or("");

    match action {
        "join" | "leave" => {
            let mut drop_empty = false;
            let (ok, msg_txt) = {
                let mut game = g_arc.lock().await;
                let (ok, msg_txt) = if action == "join" {
                    engine::add_player(&mut game, user_id, &full_name, username, false)
                } else {
                    let res = engine::remove_player(&mut game, user_id);
                    if res.0 && game.players.is_empty() {
                        drop_empty = true;
                        runner::cancel_timer(&state.bunker, &game.game_id);
                        if let Some(lmid) = game.lobby_message_id {
                            let _ = runner::safe_edit(
                                bot,
                                game.chat_id,
                                lmid,
                                "🚪 Лобби пусто — игра отменена.",
                                None,
                            )
                            .await;
                        }
                    }
                    res
                };
                if ok && !drop_empty {
                    refresh_lobby(state, &game).await;
                }
                (ok, msg_txt)
            };
            if drop_empty {
                engine::drop_game(&state.bunker, gid);
                let _ = bot.answer_callback_query(&cb.id, Some("Лобби закрыто."), false).await;
                return;
            }
            let _ = bot.answer_callback_query(&cb.id, Some(&msg_txt), !ok).await;
        }
        "add_bot" | "remove_bot" => {
            if !is_creator(state, user_id) {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("❌ Только Создатель бота."), true)
                    .await;
                return;
            }
            let mut game = g_arc.lock().await;
            let (ok, msg_txt) = if action == "add_bot" {
                engine::add_test_bot(&mut game)
            } else {
                engine::remove_test_bot(&mut game)
            };
            if ok {
                refresh_lobby(state, &game).await;
            }
            let _ = bot.answer_callback_query(&cb.id, Some(&msg_txt), !ok).await;
        }
        "settings" | "lobby" | "set" => {
            let mut game = g_arc.lock().await;
            if !can_manage(state, &game, user_id) {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("❌ Настройки меняет организатор."), true)
                    .await;
                return;
            }
            let mut notice = "⚙️".to_string();
            if action == "set" {
                let (ok, m) = engine::cycle_setting(&mut game, extra);
                if !ok {
                    let _ = bot.answer_callback_query(&cb.id, Some(&m), true).await;
                    return;
                }
                notice = m;
            }
            if action == "lobby" {
                refresh_lobby(state, &game).await;
            } else if let Some(msg) = &cb.message {
                let _ = runner::safe_edit(
                    bot,
                    game.chat_id,
                    msg.message_id,
                    &ui::format_settings_text(&game),
                    Some(ui::get_settings_keyboard(&game)),
                )
                .await;
            }
            let _ = bot.answer_callback_query(&cb.id, Some(&notice), false).await;
        }
        "cancel" => {
            {
                let mut game = g_arc.lock().await;
                if !can_manage(state, &game, user_id) {
                    let _ = bot
                        .answer_callback_query(&cb.id, Some("❌ Только организатор."), true)
                        .await;
                    return;
                }
                runner::cancel_timer(&state.bunker, &game.game_id);
                engine::cancel_game(&mut game);
                if let Some(lmid) = game.lobby_message_id {
                    let _ = runner::safe_edit(
                        bot,
                        game.chat_id,
                        lmid,
                        "🚫 Игра «Бункер» отменена.",
                        None,
                    )
                    .await;
                }
            }
            engine::drop_game(&state.bunker, gid);
            let _ = bot.answer_callback_query(&cb.id, Some("Отменено."), false).await;
        }
        "start" => {
            {
                let mut game = g_arc.lock().await;
                if !can_manage(state, &game, user_id) {
                    let _ = bot
                        .answer_callback_query(&cb.id, Some("❌ Начать может только организатор."), true)
                        .await;
                    return;
                }
                let (ok, msg_txt) = engine::start_game_engine(&mut game);
                if !ok {
                    let _ = bot.answer_callback_query(&cb.id, Some(&msg_txt), true).await;
                    return;
                }
                if let Some(lmid) = game.lobby_message_id {
                    let _ = runner::safe_edit(
                        bot,
                        game.chat_id,
                        lmid,
                        "🚀 <b>Партия началась!</b> Табло ниже 👇",
                        None,
                    )
                    .await;
                }
            }
            runner::start_game_flow(Arc::clone(state), gid).await;
            let _ = bot.answer_callback_query(&cb.id, Some("🚀 Поехали!"), false).await;
        }
        "pause" | "next_phase" => {
            let mut game = g_arc.lock().await;
            if !can_manage(state, &game, user_id) {
                let _ = bot
                    .answer_callback_query(
                        &cb.id,
                        Some("❌ Управлять игрой может только организатор."),
                        true,
                    )
                    .await;
                return;
            }
            let (ok, msg_txt) = if action == "pause" {
                engine::toggle_pause(&mut game)
            } else {
                engine::force_next_phase(&mut game)
            };
            if ok {
                runner::render_board(state, &mut game, true).await;
            }
            let _ = bot.answer_callback_query(&cb.id, Some(&msg_txt), !ok).await;
        }
        "my_cards" => {
            let mut game = g_arc.lock().await;
            let Some(p) = game.players.get(&user_id) else {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("❌ Вы не в этой партии."), true)
                    .await;
                return;
            };
            if p.cards.is_empty() {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("⌛ Карты выдаются после старта."), true)
                    .await;
                return;
            }
            if runner::send_dossier(bot, &mut game, user_id).await {
                let is_priv = cb.message.as_ref().is_some_and(|m| m.chat.is_private());
                let _ = bot
                    .answer_callback_query(
                        &cb.id,
                        Some(if is_priv { "🃏" } else { "📩 Личное дело в ЛС!" }),
                        false,
                    )
                    .await;
            } else {
                let uname = runner::get_bot_username(state).await;
                let _ = bot
                    .answer_callback_query(
                        &cb.id,
                        Some(&format!("❌ Откройте ЛС: t.me/{uname}?start={gid}")),
                        true,
                    )
                    .await;
            }
        }
        "dossier_png" => {
            let (p_name, p_seat, sc_title, sc_bunker, card_rows, sp) = {
                let game = g_arc.lock().await;
                let Some(p) = game.players.get(&user_id) else {
                    drop(game);
                    let _ = bot
                        .answer_callback_query(&cb.id, Some("❌ Вы не в этой партии."), true)
                        .await;
                    return;
                };
                let sc_title = game.scenario.as_ref().map(|s| s.title).unwrap_or("Неизвестно");
                let sc_bunker = game
                    .scenario
                    .as_ref()
                    .map(|s| s.bunker_name)
                    .unwrap_or("Неизвестно");
                let card_rows: Vec<(String, String, bool)> = p
                    .cards
                    .iter()
                    .map(|c| (c.category_name.to_string(), c.value.clone(), c.revealed))
                    .collect();
                let sp = p
                    .special_card
                    .as_ref()
                    .map(|s| (s.name, s.description, s.used));
                (p.name.clone(), p.seat, sc_title, sc_bunker, card_rows, sp)
            };
            let png = tokio::task::spawn_blocking(move || {
                render_bunker_dossier_png(&p_name, p_seat, sc_title, sc_bunker, &card_rows, sp)
            })
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_default();
            if !png.is_empty() {
                let _ = bot
                    .send_photo(
                        user_id,
                        "dossier.png",
                        Bytes::from(png),
                        Some("☢️ <b>Личное дело (PNG)</b>"),
                        None,
                    )
                    .await;
            }
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
        "reveal_menu" | "vote_menu" | "prompt" => {
            let mut game = g_arc.lock().await;
            let Some(p) = game.players.get(&user_id) else {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("❌ Вы не в этой партии."), true)
                    .await;
                return;
            };
            if !p.alive {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("💀 Вы изгнаны — только наблюдаете."), true)
                    .await;
                return;
            }
            let Some((text, kb)) = ui::prompt_for(&game, p) else {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("Сейчас от вас ничего не требуется."), true)
                    .await;
                return;
            };
            open_in_dm(state, cb, &mut game, user_id, &text, kb).await;
        }
        "reveal_do" | "reveal_none" => {
            let mut game = g_arc.lock().await;
            if !game.players.contains_key(&user_id) {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("❌ Игра не найдена."), true)
                    .await;
                return;
            }
            let (ok, priv_msg, ev) = if action == "reveal_none" {
                engine::declare_no_reveal(&mut game, user_id)
            } else {
                engine::reveal_player_card(&mut game, user_id, extra)
            };
            if !ok {
                let _ = bot.answer_callback_query(&cb.id, Some(&priv_msg), true).await;
                return;
            }
            game.push_event(ev);
            if let (Some(p), Some(msg)) = (game.players.get_mut(&user_id), &cb.message) {
                if msg.chat.is_private() {
                    p.prompt_message_id = Some(msg.message_id);
                }
            }
            let prompt = game
                .players
                .get(&user_id)
                .and_then(|p| ui::prompt_for(&game, p));
            if let Some((text, kb)) = prompt {
                let _ = runner::dm(bot, &mut game, user_id, &text, kb, false).await;
            }
            runner::render_board(state, &mut game, true).await;
            let _ = bot.answer_callback_query(&cb.id, Some(&priv_msg), false).await;
        }
        "skip" => {
            let mut game = g_arc.lock().await;
            let (ok, msg_txt) = engine::register_skip(&mut game, user_id);
            if !ok {
                let _ = bot.answer_callback_query(&cb.id, Some(&msg_txt), true).await;
                return;
            }
            runner::render_board(state, &mut game, true).await;
            let _ = bot
                .answer_callback_query(&cb.id, Some(&format!("⏭ {msg_txt}")), false)
                .await;
        }
        "vote_do" => {
            let Ok(target_id) = extra.parse::<i64>() else {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("Неверная цель."), true)
                    .await;
                return;
            };
            let mut game = g_arc.lock().await;
            let (ok, priv_msg, ev) = engine::cast_vote(&mut game, user_id, target_id);
            if !ok {
                let _ = bot.answer_callback_query(&cb.id, Some(&priv_msg), true).await;
                return;
            }
            game.push_event(ev);
            if let (Some(p), Some(msg)) = (game.players.get_mut(&user_id), &cb.message) {
                if msg.chat.is_private() {
                    p.prompt_message_id = Some(msg.message_id);
                }
            }
            let prompt = game
                .players
                .get(&user_id)
                .and_then(|p| ui::prompt_for(&game, p));
            if let Some((text, kb)) = prompt {
                let _ = runner::dm(bot, &mut game, user_id, &text, kb, false).await;
            }
            runner::render_board(state, &mut game, true).await;
            let _ = bot
                .answer_callback_query(&cb.id, Some(&format!("✅ {priv_msg}")), false)
                .await;
        }
        "spec" => {
            let mut game = g_arc.lock().await;
            let Some(p) = game.players.get(&user_id) else {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("❌ Игра не найдена."), true)
                    .await;
                return;
            };
            let Some(kb) = ui::get_special_keyboard(&game, p) else {
                let _ = bot
                    .answer_callback_query(&cb.id, Some("Спецкарта недоступна."), true)
                    .await;
                return;
            };
            let prompt_txt = ui::format_special_prompt(p);
            open_in_dm(state, cb, &mut game, user_id, &prompt_txt, Some(kb)).await;
        }
        "spec_go" => {
            let mut game = g_arc.lock().await;
            let (ok, priv_msg, ev) = engine::use_special_card(&mut game, user_id, extra);
            if !ok {
                let _ = bot.answer_callback_query(&cb.id, Some(&priv_msg), true).await;
                return;
            }
            game.push_event(ev);
            if let (Some(p), Some(msg)) = (game.players.get_mut(&user_id), &cb.message) {
                if msg.chat.is_private() {
                    p.prompt_message_id = Some(msg.message_id);
                }
            }
            let prompt = game
                .players
                .get(&user_id)
                .and_then(|p| ui::prompt_for(&game, p));
            let (full_txt, kb) = if let Some((t, kb)) = prompt {
                (format!("✨ {priv_msg}\n\n{t}"), kb)
            } else {
                (format!("✨ {priv_msg}"), None)
            };
            let _ = runner::dm(bot, &mut game, user_id, &full_txt, kb, true).await;
            runner::render_board(state, &mut game, true).await;
            let _ = bot.answer_callback_query(&cb.id, Some("✨ Применено"), false).await;
        }
        "refresh" => {
            let mut game = g_arc.lock().await;
            runner::render_board(state, &mut game, true).await;
            drop(game);
            runner::ensure_timer(Arc::clone(state), gid);
            let _ = bot.answer_callback_query(&cb.id, Some("🔄"), false).await;
        }
        _ => {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
        }
    }
}
