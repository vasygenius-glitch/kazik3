use kazik_tg::{InlineKeyboardBuilder, InlineKeyboardMarkup};

use super::data::CATEGORIES;
use super::engine::{can_use_special, force_reveal_categories, player_reveal_done, reveals_allowed, seconds_left, special_target_kind, allowed_targets};
use super::models::{shorten, BunkerGame, BunkerPlayer, Phase, BOARD_SOFT_LIMIT, EVENTS_SHOW, MAX_PLAYERS, MIN_PLAYERS};
use crate::escape::escape_html;

const SEP: &str = "━━━━━━━━━━━━━━━━";

pub fn cb(action: &str, gid: &str, extra: &str) -> String {
    format!("bnk:{action}:{gid}:{extra}")
}

pub fn parse_cb(data: &str) -> Option<(&str, &str, &str)> {
    let rest = data.strip_prefix("bnk:")?;
    let mut parts = rest.splitn(3, ':');
    let action = parts.next()?;
    let game_id = parts.next()?;
    let extra = parts.next().unwrap_or("");
    Some((action, game_id, extra))
}

pub fn fmt_timer(seconds: i64) -> String {
    if seconds <= 0 {
        return "—".to_string();
    }
    let m = seconds / 60;
    let s = seconds % 60;
    if m > 0 {
        format!("{m}:{s:02}")
    } else {
        format!("{s}с")
    }
}

pub fn deep_link(bot_username: &str, game_id: &str) -> String {
    format!("https://t.me/{bot_username}?start={game_id}")
}

pub fn format_lobby_text(game: &BunkerGame) -> String {
    let s = &game.settings;
    let mut lines = vec![
        "☢️ <b>БУНКЕР · НАБОР В УБЕЖИЩЕ</b>".to_string(),
        format!(
            "👑 {} · 👥 {}/{MAX_PLAYERS} (мин. {MIN_PLAYERS})",
            game.host_safe_name(),
            game.players.len()
        ),
        SEP.to_string(),
    ];
    if game.players.is_empty() {
        lines.push("<i>Пока никого. Жмите «Вступить».</i>".to_string());
    } else {
        for p in game.ordered_players() {
            let host_tag = if p.user_id == game.host_id { " 👑" } else { "" };
            let bot_tag = if p.is_bot { " 🤖" } else { "" };
            lines.push(format!("{}. <b>{}</b>{host_tag}{bot_tag}", p.seat, p.safe_name()));
        }
    }
    lines.push(SEP.to_string());
    lines.push(format!(
        "⏱ раскрытие {} · обсуждение {} · голосование {}",
        fmt_timer(s.reveal_seconds),
        fmt_timer(s.discussion_seconds),
        fmt_timer(s.voting_seconds)
    ));
    lines.push(format!(
        "🃏 карт: {} в 1-м раунде, далее {} · 🙈 скрыть: {} · ✨ спецкарты: {}",
        s.reveals_first_round,
        s.reveals_per_round,
        if s.allow_no_reveal { "да" } else { "нет" },
        if s.use_special_cards { "да" } else { "нет" },
    ));
    lines.push(String::new());
    lines.push("❗️ Нажмите «📩 ЛС бота» — иначе карты не придут.".to_string());
    lines.join("\n")
}

pub fn get_lobby_keyboard(
    game: &BunkerGame,
    bot_username: &str,
    show_bot_buttons: bool,
) -> InlineKeyboardMarkup {
    let gid = &game.game_id;
    let mut b = InlineKeyboardBuilder::new()
        .button("✅ Вступить", cb("join", gid, ""))
        .button("🚪 Выйти", cb("leave", gid, ""));
    if !bot_username.is_empty() {
        b = b.url_button("📩 ЛС бота", deep_link(bot_username, gid));
    }
    b = b.button("⚙️ Настройки", cb("settings", gid, ""));
    if show_bot_buttons {
        b = b
            .button("🤖 +", cb("add_bot", gid, ""))
            .button("🤖 −", cb("remove_bot", gid, ""));
    }
    b = b
        .button("🚀 НАЧАТЬ", cb("start", gid, ""))
        .button("❌ Отменить", cb("cancel", gid, ""));
    b.adjust(2).as_markup()
}

pub fn format_settings_text(_game: &BunkerGame) -> String {
    format!(
        "⚙️ <b>НАСТРОЙКИ ПАРТИИ</b>\n{SEP}\n\
         Кнопки переключают значения по кругу.\n\
         <i>Обсуждение — это время спора в чате; раскрытие и голосование происходят в ЛС бота.</i>"
    )
}

pub fn get_settings_keyboard(game: &BunkerGame) -> InlineKeyboardMarkup {
    let s = &game.settings;
    let gid = &game.game_id;
    InlineKeyboardBuilder::new()
        .button(format!("🔓 Раскрытие: {}", fmt_timer(s.reveal_seconds)), cb("set", gid, "reveal"))
        .button(format!("💬 Обсуждение: {}", fmt_timer(s.discussion_seconds)), cb("set", gid, "disc"))
        .button(format!("🗳 Голосование: {}", fmt_timer(s.voting_seconds)), cb("set", gid, "vote"))
        .button(format!("🃏 1-й раунд: {}", s.reveals_first_round), cb("set", gid, "first"))
        .button(format!("🃏 Далее: {}", s.reveals_per_round), cb("set", gid, "per"))
        .button(format!("🙈 Скрыть: {}", if s.allow_no_reveal { "да" } else { "нет" }), cb("set", gid, "nore"))
        .button(format!("✨ Спецкарты: {}", if s.use_special_cards { "да" } else { "нет" }), cb("set", gid, "spec"))
        .button(format!("👁 Голоса: {}", if s.open_votes { "открытые" } else { "тайные" }), cb("set", gid, "open"))
        .button(format!("🔔 Пинги фаз: {}", if s.phase_pings { "да" } else { "нет" }), cb("set", gid, "ping"))
        .button("⬅️ В лобби", cb("lobby", gid, ""))
        .adjust_rows(&[1, 1, 1, 2, 2, 2, 1])
        .as_markup()
}

fn status_marks(game: &BunkerGame, p: &BunkerPlayer) -> String {
    if !p.alive {
        return " 💀".to_string();
    }
    let mut marks = String::new();
    if p.shielded {
        marks.push('🛡');
    }
    if p.vote_weight > 1.0 {
        marks.push_str("⚖️");
    }
    if game.phase == Phase::Reveal && player_reveal_done(game, p) {
        marks.push_str(if p.no_reveal_choice { "🙈" } else { "✔️" });
    }
    if game.phase == Phase::Discussion && p.has_skipped {
        marks.push_str("⏭");
    }
    if game.phase.is_voting() && game.votes.contains_key(&p.user_id) {
        marks.push('✅');
    }
    if marks.is_empty() {
        String::new()
    } else {
        format!(" {marks}")
    }
}

fn hint(game: &BunkerGame) -> String {
    let alive = game.alive_players();
    let n = alive.len().max(1);
    match game.phase {
        Phase::Intro => "📜 Личные дела ушли в ЛС бота. Изучайте карты.".to_string(),
        Phase::Reveal => {
            let done = alive.iter().filter(|p| player_reveal_done(game, p)).count();
            let extra = if game.settings.allow_no_reveal {
                " Можно ничего не открывать."
            } else {
                ""
            };
            format!(
                "🔓 Откройте {} карт(ы) в ЛС бота.{extra} Определились: <b>{done}/{n}</b>",
                reveals_allowed(game)
            )
        }
        Phase::Discussion => {
            let ready = alive.iter().filter(|p| p.has_skipped).count();
            format!("💬 Спорьте в чате! Готовы голосовать: <b>{ready}/{n}</b> (кнопка «⏭ Готов»)")
        }
        Phase::Voting => format!(
            "🗳 Голосование в ЛС бота. Проголосовали: <b>{}/{n}</b>",
            game.votes.len()
        ),
        Phase::Tiebreak => {
            let names = game
                .tie_candidates
                .iter()
                .filter_map(|t| game.players.get(t).map(|p| format!("<b>{}</b>", p.safe_name())))
                .collect::<Vec<_>>()
                .join(", ");
            format!("⚖️ Переголосование: {names} · <b>{}/{n}</b>", game.votes.len())
        }
        _ => "🏁 Партия завершена.".to_string(),
    }
}

fn render_board_level(game: &BunkerGame, level: usize) -> String {
    let sc = game.scenario.as_ref();
    let left = seconds_left(game);
    let timer = if game.is_paused {
        " · ⏸ <b>ПАУЗА</b>".to_string()
    } else if game.timer_seconds > 0 && left > 0 {
        let bucket = ((left + 9) / 10) * 10;
        format!(" · ⏳ ~{}", fmt_timer(bucket))
    } else {
        String::new()
    };

    let mut out = vec![
        format!(
            "☢️ <b>БУНКЕР</b> · {}",
            sc.map(|s| escape_html(s.title)).unwrap_or_else(|| "—".into())
        ),
        format!(
            "🏚 {} · 🎟 мест {} · 👥 живых {}/{}",
            sc.map(|s| escape_html(s.bunker_name))
                .unwrap_or_else(|| "—".into()),
            game.capacity,
            game.alive_count(),
            game.players.len()
        ),
        format!(
            "🔁 раунд <b>{}/{}</b> · <b>{}</b>{timer}",
            game.current_round,
            game.total_rounds,
            game.phase.title()
        ),
        SEP.to_string(),
    ];

    for p in game.ordered_players() {
        let rev = p.revealed_cards();
        let hid = p.hidden_cards();
        let total = if p.cards.is_empty() {
            CATEGORIES.len()
        } else {
            p.cards.len()
        };
        let head = format!(
            "{} <b>#{} {}</b>{}{} — {}/{total}",
            if p.alive { "👤" } else { "💀" },
            p.seat,
            p.safe_name(),
            if p.is_bot { " 🤖" } else { "" },
            status_marks(game, p),
            rev.len()
        );
        if level >= 2 {
            out.push(head);
            continue;
        }
        if level == 1 {
            let shown = rev
                .iter()
                .take(3)
                .map(|c| format!("{}{}", c.icon, escape_html(&shorten(&c.value, 16))))
                .collect::<Vec<_>>()
                .join(" · ");
            let more = if rev.len() > 3 {
                format!(" +{}", rev.len() - 3)
            } else {
                String::new()
            };
            let lock = if hid.is_empty() {
                String::new()
            } else {
                format!(" · 🔒{}", hid.len())
            };
            if rev.is_empty() && hid.is_empty() {
                out.push(head);
            } else {
                out.push(format!("{head}\n   {shown}{more}{lock}"));
            }
            continue;
        }
        out.push(String::new());
        out.push(head);
        for c in rev {
            out.push(format!(
                "   {} <b>{}:</b> {}",
                c.icon,
                escape_html(c.category_name),
                escape_html(&shorten(&c.value, 56))
            ));
        }
        if !hid.is_empty() {
            let icons = hid.iter().map(|c| c.icon).collect::<Vec<_>>().join(" ");
            out.push(format!("   🔒 {icons}"));
        }
    }

    if !game.events.is_empty() {
        out.push(String::new());
        out.push(SEP.to_string());
        let start = game.events.len().saturating_sub(EVENTS_SHOW);
        for ev in &game.events[start..] {
            out.push(ev.clone());
        }
    }
    out.push(SEP.to_string());
    out.push(hint(game));
    out.join("\n")
}

pub fn format_board_text(game: &BunkerGame) -> String {
    for lvl in 0..=2 {
        let t = render_board_level(game, lvl);
        if t.chars().count() <= BOARD_SOFT_LIMIT || lvl == 2 {
            return t.chars().take(BOARD_SOFT_LIMIT).collect();
        }
    }
    String::new()
}

pub fn get_board_keyboard(game: &BunkerGame, bot_username: &str) -> Option<InlineKeyboardMarkup> {
    if game.phase.is_over() {
        return None;
    }
    let gid = &game.game_id;
    let mut b = InlineKeyboardBuilder::new();
    match game.phase {
        Phase::Reveal => b = b.button("🔓 Открыть карту", cb("reveal_menu", gid, "")),
        Phase::Discussion => b = b.button("⏭ Готов голосовать", cb("skip", gid, "")),
        p if p.is_voting() => b = b.button("🗳 Голосовать", cb("vote_menu", gid, "")),
        _ => b = b.button("🃏 Личное дело", cb("my_cards", gid, "")),
    }
    let pause_btn = if game.is_paused {
        "▶️ Снять"
    } else {
        "⏸ Пауза"
    };
    b = b
        .button(pause_btn, cb("pause", gid, ""))
        .button("⏩ След. фаза", cb("next_phase", gid, ""))
        .button("🃏 Моё дело", cb("my_cards", gid, ""))
        .button("🔄", cb("refresh", gid, ""));
    if !bot_username.is_empty() {
        b = b.url_button("📩 ЛС", deep_link(bot_username, gid));
        Some(b.adjust_rows(&[1, 2, 3]).as_markup())
    } else {
        Some(b.adjust_rows(&[1, 2, 2]).as_markup())
    }
}

pub fn format_dossier_text(game: &BunkerGame, player: &BunkerPlayer) -> String {
    let mut lines = vec![
        "☢️ <b>ЛИЧНОЕ ДЕЛО</b> <i>(видите только вы)</i>".to_string(),
        format!("👤 {} · место #{}", player.safe_name(), player.seat),
    ];
    if let Some(sc) = &game.scenario {
        lines.push(format!(
            "{} {} · 🏚 {} · 🎟 мест {}",
            sc.icon,
            escape_html(sc.title),
            escape_html(sc.bunker_name),
            game.capacity
        ));
    }
    lines.push(SEP.to_string());
    for c in &player.cards {
        let mark = if c.revealed { "🔓" } else { "🔒" };
        lines.push(format!(
            "{mark} {} <b>{}:</b> {}",
            c.icon,
            escape_html(c.category_name),
            escape_html(&c.value)
        ));
    }
    if let Some(s) = &player.special_card {
        lines.push(SEP.to_string());
        lines.push(format!(
            "✨ <b>{} {}</b>{}",
            s.icon,
            escape_html(s.name),
            if s.used { " <i>(использована)</i>" } else { "" }
        ));
        lines.push(format!("<i>{}</i>", escape_html(s.description)));
    }
    lines.push(SEP.to_string());
    lines.push("🔒 — в секрете, 🔓 — уже видно всему чату.".to_string());
    lines.join("\n")
}

pub fn get_dossier_keyboard(game: &BunkerGame, player: &BunkerPlayer) -> InlineKeyboardMarkup {
    let gid = &game.game_id;
    let mut b = InlineKeyboardBuilder::new();
    if game.phase == Phase::Reveal && player.alive {
        b = b.button("🔓 Открыть карту", cb("reveal_menu", gid, ""));
    } else if game.phase.is_voting() && player.alive {
        b = b.button("🗳 Голосовать", cb("vote_menu", gid, ""));
    }
    if can_use_special(game, player) {
        b = b.button("✨ Спецкарта", cb("spec", gid, ""));
    }
    b = b
        .button("🖼 PNG-Досье", cb("dossier_png", gid, ""))
        .button("🔄 Обновить", cb("my_cards", gid, ""));
    b.adjust(1).as_markup()
}

pub fn format_reveal_prompt(game: &BunkerGame, player: &BunkerPlayer) -> String {
    let limit = reveals_allowed(game);
    let left = limit.saturating_sub(player.reveals_this_round);
    if player_reveal_done(game, player) {
        return format!(
            "✅ <b>Раунд {}:</b> выбор сделан.\n<i>Ждём остальных… ⏳ {}</i>",
            game.current_round,
            fmt_timer(seconds_left(game))
        );
    }
    let mut lines = vec![
        format!("🔓 <b>РАУНД {} · РАСКРЫТИЕ</b>", game.current_round),
        format!(
            "⏳ {} · открыть карт: <b>{left}</b> из {limit}",
            fmt_timer(seconds_left(game))
        ),
        "Что показать чату?".to_string(),
    ];
    if game.settings.allow_no_reveal {
        lines.push("<i>Можно ничего не открывать — но это подозрительно.</i>".to_string());
    }
    lines.join("\n")
}

pub fn get_reveal_keyboard(game: &BunkerGame, player: &BunkerPlayer) -> Option<InlineKeyboardMarkup> {
    if game.phase != Phase::Reveal || !player.alive {
        return None;
    }
    let gid = &game.game_id;
    let mut b = InlineKeyboardBuilder::new();
    if !player_reveal_done(game, player) {
        for c in player.hidden_cards() {
            b = b.button(
                format!("{} {}: {}", c.icon, c.category_name, shorten(&c.value, 22)),
                cb("reveal_do", gid, c.category_id),
            );
        }
        if game.settings.allow_no_reveal && player.reveals_this_round == 0 {
            b = b.button("🙈 Ничего не открывать", cb("reveal_none", gid, ""));
        }
    }
    if can_use_special(game, player) {
        b = b.button("✨ Спецкарта", cb("spec", gid, ""));
    }
    b = b.button("🃏 Моё дело", cb("my_cards", gid, ""));
    Some(b.adjust(1).as_markup())
}

pub fn format_vote_prompt(game: &BunkerGame, player: &BunkerPlayer) -> String {
    let title = if game.phase == Phase::Tiebreak {
        "⚖️ ПЕРЕГОЛОСОВАНИЕ"
    } else {
        "🗳 ГОЛОСОВАНИЕ"
    };
    if game.votes.contains_key(&player.user_id) {
        return format!(
            "✅ Голос принят.\n<i>Ждём остальных… ⏳ {}</i>",
            fmt_timer(seconds_left(game))
        );
    }
    let kind = if game.settings.open_votes {
        "открытое"
    } else {
        "тайное"
    };
    format!(
        "<b>{title} · РАУНД {}</b>\n⏳ {} · голос {kind}\nКого выгоняем из бункера?",
        game.current_round,
        fmt_timer(seconds_left(game))
    )
}

pub fn get_vote_keyboard(game: &BunkerGame, player: &BunkerPlayer) -> Option<InlineKeyboardMarkup> {
    if !game.phase.is_voting() || !player.alive {
        return None;
    }
    let gid = &game.game_id;
    let mut b = InlineKeyboardBuilder::new();
    if !game.votes.contains_key(&player.user_id) {
        for tid in allowed_targets(game, player.user_id) {
            if tid == 0 {
                b = b.button("🚫 Никого не изгонять", cb("vote_do", gid, "0"));
            } else if let Some(t) = game.players.get(&tid) {
                b = b.button(
                    format!(
                        "#{} {} · открыто {}",
                        t.seat,
                        shorten(&t.name, 18),
                        t.revealed_cards().len()
                    ),
                    cb("vote_do", gid, &tid.to_string()),
                );
            }
        }
    }
    if can_use_special(game, player) {
        b = b.button("✨ Спецкарта", cb("spec", gid, ""));
    }
    b = b.button("🃏 Моё дело", cb("my_cards", gid, ""));
    Some(b.adjust(1).as_markup())
}

pub fn format_special_prompt(player: &BunkerPlayer) -> String {
    let Some(s) = &player.special_card else {
        return "У вас нет спецкарты.".to_string();
    };
    let tail = match special_target_kind(s.id) {
        Some("player") => "Выберите игрока:",
        Some("category") => "Выберите категорию:",
        _ => "Применить сейчас?",
    };
    format!(
        "✨ <b>{} {}</b>\n<i>{}</i>\n\n{tail}",
        s.icon,
        escape_html(s.name),
        escape_html(s.description)
    )
}

pub fn get_special_keyboard(game: &BunkerGame, player: &BunkerPlayer) -> Option<InlineKeyboardMarkup> {
    if !can_use_special(game, player) {
        return None;
    }
    let s = player.special_card.as_ref()?;
    let gid = &game.game_id;
    let kind = special_target_kind(s.id);
    let mut b = InlineKeyboardBuilder::new();
    if kind == Some("player") {
        for t in game.alive_players() {
            if t.user_id != player.user_id && !t.hidden_cards().is_empty() {
                b = b.button(
                    format!("#{} {}", t.seat, shorten(&t.name, 18)),
                    cb("spec_go", gid, &t.user_id.to_string()),
                );
            }
        }
    } else if kind == Some("category") {
        for cid in force_reveal_categories(game) {
            if let Some(&(_, n, i)) = CATEGORIES.iter().find(|&&(id, _, _)| id == cid) {
                b = b.button(format!("{i} {n}"), cb("spec_go", gid, cid));
            }
        }
    } else {
        b = b.button("✅ Применить", cb("spec_go", gid, ""));
    }
    b = b.button("⬅️ Назад", cb("prompt", gid, ""));
    Some(b.adjust(1).as_markup())
}

pub fn format_intro_text(game: &BunkerGame) -> String {
    let Some(sc) = &game.scenario else {
        return "📜 Брифинг недоступен.".to_string();
    };
    let rooms = if sc.bunker_rooms.is_empty() {
        "—".to_string()
    } else {
        sc.bunker_rooms
            .iter()
            .map(|r| escape_html(r))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let problems = if sc.problems.is_empty() {
        "нет данных".to_string()
    } else {
        sc.problems
            .iter()
            .map(|p| escape_html(p))
            .collect::<Vec<_>>()
            .join(" · ")
    };
    format!(
        "{} <b>{}</b> · <i>{}</i>\n{}\n🏚 <b>{}</b> ({}) · {rooms}\n📦 {} · ⏱ {} год(а)\n⚠️ {problems}",
        sc.icon,
        escape_html(sc.title),
        escape_html(sc.rarity),
        escape_html(sc.intro_text),
        escape_html(sc.bunker_name),
        escape_html(sc.bunker_size),
        escape_html(sc.supplies),
        sc.duration_years
    )
}

pub fn prompt_for(
    game: &BunkerGame,
    player: &BunkerPlayer,
) -> Option<(String, Option<InlineKeyboardMarkup>)> {
    if player.is_bot || !player.alive {
        return None;
    }
    if game.phase == Phase::Reveal {
        return Some((format_reveal_prompt(game, player), get_reveal_keyboard(game, player)));
    }
    if game.phase.is_voting() {
        return Some((format_vote_prompt(game, player), get_vote_keyboard(game, player)));
    }
    None
}
