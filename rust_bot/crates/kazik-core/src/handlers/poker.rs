use std::collections::{HashMap, HashSet};
use std::time::Duration;

use kazik_tg::{
    BotClient, CallbackQuery, EditMessageTextParams, InlineKeyboardBuilder, InlineKeyboardButton,
    InlineKeyboardMarkup, Message, SendMessageParams,
};
use rand::seq::SliceRandom;
use rand::Rng;

use crate::cards::{Card, RANKS, SUITS};
use crate::casino_utils::ask_casino_confirmation;
use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::state::{AppState, PokerSession, PokerStats};
use crate::utils::format_spaces;

pub const MIN_BET: i64 = 100;
pub const MAX_BET: i64 = 50_000_000;
pub const CREDIT_LIMIT: i64 = -5000;
const HAND_SIZE: usize = 5;
const HIGH_CARD_VALUE: i64 = 11;
const MEGA_WIN_MULTIPLIER: i64 = 25;
const SEPARATOR_LINE: &str = "━━━━━━━━━━━━━━━━━━━━━━━━━━━";
const DOUBLE_LINE: &str = "═══════════════════════════";

const PAYOUT_ORDER: &[(&str, i64)] = &[
    ("Royal Flush", 250),
    ("Straight Flush", 50),
    ("Four of a Kind", 25),
    ("Full House", 9),
    ("Flush", 6),
    ("Straight", 4),
    ("Three of a Kind", 3),
    ("Two Pair", 2),
    ("Jacks or Better", 1),
];

fn payout_multiplier(combo: &str) -> i64 {
    PAYOUT_ORDER
        .iter()
        .find(|(name, _)| *name == combo)
        .map(|(_, m)| *m)
        .unwrap_or(0)
}

fn combo_display(combo: &str) -> &'static str {
    match combo {
        "Royal Flush" => "🌟 Роял Флеш",
        "Straight Flush" => "💎 Стрит-флеш",
        "Four of a Kind" => "🔥 Каре",
        "Full House" => "🏠 Фулл-хаус",
        "Flush" => "🌊 Флеш",
        "Straight" => "➡️ Стрит",
        "Three of a Kind" => "🎯 Сет (тройка)",
        "Two Pair" => "👬 Две пары",
        "Jacks or Better" => "🤴 Пара J/Q/K/A",
        _ => "❌ Нет комбинации",
    }
}

fn combo_description(combo: &str) -> &'static str {
    match combo {
        "Royal Flush" => "10, J, Q, K, A одной масти — максимум!",
        "Straight Flush" => "5 карт по порядку одной масти",
        "Four of a Kind" => "4 карты одного ранга (4 туза и т.п.)",
        "Full House" => "Тройка + пара (например, 3 дамы + 2 семёрки)",
        "Flush" => "Любые 5 карт одной масти",
        "Straight" => "5 карт по порядку любых мастей",
        "Three of a Kind" => "3 карты одного ранга",
        "Two Pair" => "Две разные пары карт",
        "Jacks or Better" => "Пара валетов, дам, королей или тузов",
        _ => "Соберите хотя бы пару валетов!",
    }
}

fn rank_value(rank: &str) -> i64 {
    match rank {
        "2" => 2,
        "3" => 3,
        "4" => 4,
        "5" => 5,
        "6" => 6,
        "7" => 7,
        "8" => 8,
        "9" => 9,
        "10" => 10,
        "J" => 11,
        "Q" => 12,
        "K" => 13,
        "A" => 14,
        _ => 0,
    }
}

fn suit_emoji(raw: &str) -> &str {
    match raw {
        "♠" => "♠️",
        "♣" => "♣️",
        "♥" => "♥️",
        "♦" => "♦️",
        other => other,
    }
}

fn format_card(card: &Card) -> String {
    format!("{}{}", card.rank, suit_emoji(&card.suit))
}

fn unique_card(exclude: &[Card]) -> Card {
    let mut rng = rand::thread_rng();
    loop {
        let rank = *RANKS.choose(&mut rng).unwrap();
        let suit = *SUITS.choose(&mut rng).unwrap();
        if !exclude.iter().any(|c| c.rank == rank && c.suit == suit) {
            return Card::new(rank, suit);
        }
    }
}

pub fn deal_initial_hand() -> Vec<Card> {
    let mut hand = Vec::with_capacity(HAND_SIZE);
    for _ in 0..HAND_SIZE {
        hand.push(unique_card(&hand));
    }
    hand
}

pub fn redraw_cards(cards: &[Card], held_indices: &[usize]) -> Vec<Card> {
    let mut hand = cards.to_vec();
    for i in 0..HAND_SIZE.min(hand.len()) {
        if !held_indices.contains(&i) {
            hand[i] = unique_card(&hand);
        }
    }
    hand
}

pub fn evaluate_hand(cards: &[Card]) -> &'static str {
    if cards.len() != HAND_SIZE {
        return "Nothing";
    }
    let mut rank_counts: HashMap<&str, usize> = HashMap::new();
    let mut suits: HashSet<&str> = HashSet::new();
    let mut vals: Vec<i64> = Vec::with_capacity(HAND_SIZE);
    for c in cards {
        *rank_counts.entry(c.rank.as_str()).or_insert(0) += 1;
        suits.insert(c.suit.as_str());
        vals.push(rank_value(&c.rank));
    }
    vals.sort_unstable();
    let mut counts: Vec<usize> = rank_counts.values().copied().collect();
    counts.sort_unstable_by(|a, b| b.cmp(a));

    let flush = suits.len() == 1;
    let unique_vals: HashSet<i64> = vals.iter().copied().collect();
    let normal_straight = unique_vals.len() == HAND_SIZE && (vals[4] - vals[0] == 4);
    let wheel_straight = vals == [2, 3, 4, 5, 14];
    let straight = normal_straight || wheel_straight;
    let royal = !wheel_straight && vals[0] == 10 && vals[4] == 14;

    if flush && straight {
        return if royal {
            "Royal Flush"
        } else {
            "Straight Flush"
        };
    }
    if counts[0] == 4 {
        return "Four of a Kind";
    }
    if counts == [3, 2] {
        return "Full House";
    }
    if flush {
        return "Flush";
    }
    if straight {
        return "Straight";
    }
    if counts[0] == 3 {
        return "Three of a Kind";
    }
    if counts.len() >= 2 && counts[0] == 2 && counts[1] == 2 {
        return "Two Pair";
    }
    if counts[0] == 2 {
        if let Some((&pair_rank, _)) = rank_counts.iter().find(|(_, &c)| c == 2) {
            if rank_value(pair_rank) >= HIGH_CARD_VALUE {
                return "Jacks or Better";
            }
        }
    }
    "Nothing"
}

pub fn get_winning_card_indices(cards: &[Card], combo: &str) -> HashSet<usize> {
    if combo == "Nothing" {
        return HashSet::new();
    }
    if matches!(
        combo,
        "Royal Flush" | "Straight Flush" | "Flush" | "Straight"
    ) {
        return (0..HAND_SIZE).collect();
    }
    let mut rank_counts: HashMap<&str, usize> = HashMap::new();
    for c in cards {
        *rank_counts.entry(c.rank.as_str()).or_insert(0) += 1;
    }
    let target_ranks: HashSet<&str> = match combo {
        "Four of a Kind" => rank_counts
            .into_iter()
            .filter(|(_, cnt)| *cnt == 4)
            .map(|(r, _)| r)
            .collect(),
        "Full House" => rank_counts
            .into_iter()
            .filter(|(_, cnt)| *cnt >= 2)
            .map(|(r, _)| r)
            .collect(),
        "Three of a Kind" => rank_counts
            .into_iter()
            .filter(|(_, cnt)| *cnt == 3)
            .map(|(r, _)| r)
            .collect(),
        "Two Pair" => rank_counts
            .into_iter()
            .filter(|(_, cnt)| *cnt == 2)
            .map(|(r, _)| r)
            .collect(),
        "Jacks or Better" => rank_counts
            .into_iter()
            .filter(|(r, cnt)| *cnt == 2 && rank_value(r) >= HIGH_CARD_VALUE)
            .map(|(r, _)| r)
            .collect(),
        _ => HashSet::new(),
    };
    cards
        .iter()
        .enumerate()
        .filter(|(_, c)| target_ranks.contains(c.rank.as_str()))
        .map(|(i, _)| i)
        .collect()
}

pub fn get_smart_hint(cards: &[Card]) -> String {
    let combo = evaluate_hand(cards);
    let mult = payout_multiplier(combo);
    if combo != "Nothing" && mult >= 4 {
        return format!(
            "💡 <b>Совет:</b> Уже есть {}! Удержите все 5 карт.",
            combo_display(combo)
        );
    }
    let mut rank_counts: HashMap<&str, usize> = HashMap::new();
    let mut suit_counts: HashMap<&str, usize> = HashMap::new();
    for c in cards {
        *rank_counts.entry(c.rank.as_str()).or_insert(0) += 1;
        *suit_counts.entry(c.suit.as_str()).or_insert(0) += 1;
    }
    if let Some((&triple, _)) = rank_counts.iter().find(|(_, &c)| c == 3) {
        return format!("💡 <b>Совет:</b> Держите тройку <b>{triple}</b> и тяните каре или фулл-хаус.");
    }
    let pairs: Vec<&str> = rank_counts
        .iter()
        .filter(|(_, &c)| c == 2)
        .map(|(&r, _)| r)
        .collect();
    if pairs.len() == 2 {
        return "💡 <b>Совет:</b> Две пары! Держите обе и тяните фулл-хаус.".to_string();
    }
    if pairs.len() == 1 {
        let p = pairs[0];
        if rank_value(p) >= HIGH_CARD_VALUE {
            return format!("💡 <b>Совет:</b> Пара <b>{p}</b> — уже выплата 1:1. Держите и улучшайте.");
        }
        return format!("💡 <b>Совет:</b> Маленькая пара <b>{p}</b>. Держите — есть шанс на сет.");
    }
    if let Some((&suit, &cnt)) = suit_counts.iter().max_by_key(|(_, &c)| c) {
        if cnt == 4 {
            return format!(
                "💡 <b>Совет:</b> 4 карты масти {} — держите их, есть шанс на флеш!",
                suit_emoji(suit)
            );
        }
    }
    if cards.iter().any(|c| rank_value(&c.rank) >= HIGH_CARD_VALUE) {
        return "💡 <b>Совет:</b> Держите старшие карты (J/Q/K/A) — шанс на пару.".to_string();
    }
    "💡 <b>Совет:</b> Слабая рука. Сбросьте все 5 карт и попробуйте удачу!".to_string()
}

fn render_card_list(cards: &[Card], held: &[usize], highlight: &HashSet<usize>) -> String {
    cards
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let (badge, label) = if highlight.contains(&i) {
                ("🏆", "<b>ВЫИГРЫШНАЯ</b>")
            } else if held.contains(&i) {
                ("🔒", "<b>Удержана</b>")
            } else {
                ("🔄", "<i>Будет сброшена</i>")
            };
            format!("  {badge}  <code>{}.</code> <b>{}</b> — {label}", i + 1, format_card(c))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn game_screen_text(
    cards: &[Card],
    held: &[usize],
    full_name: &str,
    bet: i64,
    status_text: &str,
    show_hint: bool,
) -> String {
    let header = format!(
        "🎰 <b>ВИДЕОПОКЕР</b> · <i>Jacks or Better</i> 🎰\n\
         {DOUBLE_LINE}\n\
         👤 <b>Игрок:</b> {full_name}\n\
         💰 <b>Ставка:</b> {} сыр.\n\
         {SEPARATOR_LINE}",
        format_spaces(bet)
    );
    let body = render_card_list(cards, held, &HashSet::new());
    let combo = evaluate_hand(cards);
    let potential = if show_hint && combo != "Nothing" {
        format!(
            "\n🎲 <b>Сейчас на руках:</b> {} (x{})",
            combo_display(combo),
            payout_multiplier(combo)
        )
    } else {
        String::new()
    };
    let hint = if show_hint {
        format!("\n{}", get_smart_hint(cards))
    } else {
        String::new()
    };
    format!("{header}\n{body}\n{potential}{SEPARATOR_LINE}\n{status_text}{hint}")
}

fn poker_keyboard(game_id: &str, held: &[usize]) -> InlineKeyboardMarkup {
    let row1: Vec<InlineKeyboardButton> = (0..3)
        .map(|i| {
            let em = if held.contains(&i) { "🔒" } else { "🔄" };
            InlineKeyboardButton {
                text: format!("{em} {}", i + 1),
                callback_data: Some(format!("poker_hold_{game_id}_{i}")),
                url: None,
                web_app: None,
            }
        })
        .collect();
    let row2: Vec<InlineKeyboardButton> = (3..5)
        .map(|i| {
            let em = if held.contains(&i) { "🔒" } else { "🔄" };
            InlineKeyboardButton {
                text: format!("{em} {}", i + 1),
                callback_data: Some(format!("poker_hold_{game_id}_{i}")),
                url: None,
                web_app: None,
            }
        })
        .collect();
    let row3 = vec![
        InlineKeyboardButton {
            text: "💡 Подсказка".into(),
            callback_data: Some(format!("poker_hint_{game_id}")),
            url: None,
            web_app: None,
        },
        InlineKeyboardButton {
            text: "❌ Сброс всех".into(),
            callback_data: Some(format!("poker_reset_{game_id}")),
            url: None,
            web_app: None,
        },
    ];
    let row4 = vec![InlineKeyboardButton {
        text: "🎰 ОБМЕНЯТЬ КАРТЫ".into(),
        callback_data: Some(format!("poker_draw_{game_id}")),
        url: None,
        web_app: None,
    }];
    let row5 = vec![
        InlineKeyboardButton {
            text: "📖 Правила".into(),
            callback_data: Some(format!("poker_help_{game_id}")),
            url: None,
            web_app: None,
        },
        InlineKeyboardButton {
            text: "💰 Выплаты".into(),
            callback_data: Some(format!("poker_payouts_{game_id}")),
            url: None,
            web_app: None,
        },
    ];
    InlineKeyboardMarkup {
        inline_keyboard: vec![row1, row2, row3, row4, row5],
    }
}

fn tutorial_text() -> String {
    format!(
        "📖 <b>КАК ИГРАТЬ В ВИДЕОПОКЕР</b>\n\
         {DOUBLE_LINE}\n\
         🎯 <b>Цель:</b> собрать одну из выигрышных комбинаций.\n\n\
         🎮 <b>Правила игры:</b>\n\
           <b>1.</b> Вы делаете ставку командой <code>/poker 100</code>.\n\
           <b>2.</b> Получаете 5 случайных карт.\n\
           <b>3.</b> Решаете, какие оставить (🔒 Hold), нажав на номер.\n\
           <b>4.</b> Нажимаете <b>«Обменять»</b> — несохранённые карты\n\
                заменяются новыми.\n\
           <b>5.</b> Если итоговая рука — выигрышная комбинация,\n\
                вы получаете выплату по таблице.\n\n\
         💡 <b>Подсказки:</b>\n\
           • Минимальная выплата — за пару валетов и выше.\n\
           • Не сбрасывайте уже готовые комбинации!\n\
           • Если есть 4 карты одной масти — стремитесь к флешу.\n\
           • Если 4 карты подряд — пытайтесь поймать стрит.\n\
           • Кнопка <b>«Сбросить все»</b> снимает все Hold-метки.\n\n\
         {SEPARATOR_LINE}\n\
         💰 <b>Ставки:</b>\n\
           • Минимальная: <b>{}</b> сыр.\n\
           • Максимальная: <b>{}</b> сыр.\n\n\
         📊 Нажмите кнопку ниже, чтобы увидеть таблицу выплат.",
        format_spaces(MIN_BET),
        format_spaces(MAX_BET)
    )
}

fn payout_table_text() -> String {
    let mut lines = vec![
        "💰 <b>ТАБЛИЦА ВЫПЛАТ</b>".to_string(),
        DOUBLE_LINE.to_string(),
    ];
    for &(combo, mult) in PAYOUT_ORDER {
        lines.push(format!(
            "<b>x{mult:<3}</b> · {}\n      <i>{}</i>",
            combo_display(combo),
            combo_description(combo)
        ));
    }
    lines.push(DOUBLE_LINE.to_string());
    lines.push("ℹ️ Множитель умножается на размер вашей ставки.".to_string());
    lines.join("\n")
}

fn update_stats(state: &AppState, user_id: i64, combo: &str, win_amount: i64) -> PokerStats {
    let mut entry = state.poker_stats.entry(user_id).or_insert_with(|| PokerStats {
        best: "Nothing".to_string(),
        ..Default::default()
    });
    let st = entry.value_mut();
    st.games += 1;
    if win_amount > 0 {
        st.wins += 1;
        st.total_won += win_amount;
        if win_amount > st.biggest_win {
            st.biggest_win = win_amount;
        }
    }
    if payout_multiplier(combo) > payout_multiplier(&st.best) {
        st.best = combo.to_string();
    }
    st.clone()
}

pub async fn cmd_poker(state: &AppState, bot: &BotClient, message: &Message, args: &str) {
    let Some(user) = &message.from else { return };
    let chat_id = message.chat.id;
    let user_id = user.id;
    let full_name = escape_html(&user.full_name());

    state.active_poker_games.remove(&(chat_id, user_id));

    let Ok(data) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), user.username.as_deref())
        .await
    else {
        return;
    };
    if data
        .get("is_banned")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return;
    }
    let active =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&data))
            .await;
    if active.iter().any(|d| d == "gonorrhea") {
        let _ = bot
            .send_html(
                chat_id,
                "🦠 <b>Гонорея</b>: Крупье брезгует раздавать тебе карты.\nСначала вылечись — и возвращайся за стол!",
            )
            .await;
        return;
    }

    let token = args.split_whitespace().next().unwrap_or("");
    if token.is_empty() {
        let kb = InlineKeyboardBuilder::new()
            .button("💰 Таблица выплат", "poker_payouts_static")
            .as_markup();
        let _ = bot
            .send_message(SendMessageParams::new(chat_id, tutorial_text()).markup(Some(kb)))
            .await;
        return;
    }

    let Ok(bet) = token.parse::<i64>() else {
        let _ = bot
            .send_html(
                chat_id,
                format!("❗ Ставка должна быть числом.\nПример: <code>/poker {MIN_BET}</code>"),
            )
            .await;
        return;
    };
    if !(MIN_BET..=MAX_BET).contains(&bet) {
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "❗ Ставка должна быть в диапазоне\n<b>{}</b> — <b>{}</b> сыроежек.",
                    format_spaces(MIN_BET),
                    format_spaces(MAX_BET)
                ),
            )
            .await;
        return;
    }

    let bal = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    if (bal as i128) - (bet as i128) < (CREDIT_LIMIT as i128) {
        let _ = bot
            .send_html(
                chat_id,
                format!(
                    "💳 Ваш кредитный лимит ({}) исчерпан.\nПополните баланс, чтобы продолжить игру.",
                    format_spaces(CREDIT_LIMIT)
                ),
            )
            .await;
        return;
    }

    ask_casino_confirmation(bot, message, "poker", bet, None).await;
}

pub async fn cb_poker_confirm(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let Some(msg) = &cb.message else { return };
    let parts: Vec<&str> = cb.data.as_deref().unwrap_or("").split('_').collect();
    let Some(bet) = parts.get(3).and_then(|s| s.parse::<i64>().ok()) else {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⚠️ Ошибка ставки."), true)
            .await;
        return;
    };
    if let Some(owner_id) = parts.get(4).and_then(|s| s.parse::<i64>().ok()) {
        if cb.from.id != owner_id {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⛔ Это не ваша ставка!"), true)
                .await;
            return;
        }
    }
    if !(MIN_BET..=MAX_BET).contains(&bet) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("⚠️ Некорректная ставка."), true)
            .await;
        return;
    }

    let chat_id = msg.chat.id;
    let user_id = cb.from.id;
    let msg_id = msg.message_id;
    if !state.confirm_locks.try_acquire(chat_id, msg_id) {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Ваша ставка уже обрабатывается..."), true)
            .await;
        return;
    }

    let full_name = escape_html(&cb.from.full_name());
    let Ok(udata) = state
        .user_mgr
        .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
        .await
    else {
        state.confirm_locks.release(chat_id, msg_id);
        return;
    };
    if udata.get("is_banned").and_then(|v| v.as_bool()).unwrap_or(false) {
        state.confirm_locks.release(chat_id, msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("⛔ Вы заблокированы."), true)
            .await;
        return;
    }
    let active =
        get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&udata))
            .await;
    if active.iter().any(|d| d == "gonorrhea") {
        state.confirm_locks.release(chat_id, msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("🦠 Крупье брезгует вами! Лечитесь."), true)
            .await;
        return;
    }

    if !matches!(
        state
            .user_mgr
            .update_user_balance(chat_id, user_id, -bet, Some(CREDIT_LIMIT))
            .await,
        Ok(Some(_))
    ) {
        state.confirm_locks.release(chat_id, msg_id);
        let _ = bot
            .answer_callback_query(&cb.id, Some("💸 Недостаточно средств для ставки!"), true)
            .await;
        return;
    }

    let _ = bot.delete_message(chat_id, msg_id).await;
    let game_id = format!("{chat_id}_{user_id}_{msg_id}");
    let cards = deal_initial_hand();

    state.active_poker_games.insert(
        (chat_id, user_id),
        PokerSession {
            game_id: game_id.clone(),
            user_id,
            chat_id,
            full_name: full_name.clone(),
            bet,
            cards: cards.clone(),
            held_indices: Vec::new(),
        },
    );

    let deal_msg = bot
        .send_html(chat_id, "🎴 <b>Крупье тасует колоду...</b>")
        .await
        .ok();
    tokio::time::sleep(Duration::from_millis(250)).await;
    if let Some(ref dm) = deal_msg {
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(
                chat_id,
                dm.message_id,
                "🎴 <b>Раздача карт...</b>  🂠 🂠 🂠 🂠 🂠",
            ))
            .await;
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let screen = game_screen_text(
        &cards,
        &[],
        &full_name,
        bet,
        "👆 <b>Ваш ход!</b> Нажмите номера карт, которые хотите\nоставить (🔒), и нажмите <b>«Обменять карты»</b>.",
        true,
    );
    let kb = poker_keyboard(&game_id, &[]);
    let edited = if let Some(dm) = deal_msg {
        bot.edit_message_text(
            EditMessageTextParams::new(chat_id, dm.message_id, &screen).markup(Some(kb.clone())),
        )
        .await
        .is_ok()
    } else {
        false
    };
    if !edited
        && bot
            .send_message(SendMessageParams::new(chat_id, screen).markup(Some(kb)))
            .await
            .is_err()
    {
        state.active_poker_games.remove(&(chat_id, user_id));
        let _ = state.user_mgr.update_user_balance(chat_id, user_id, bet, None).await;
    }

    state.confirm_locks.release(chat_id, msg_id);
    let _ = bot.answer_callback_query(&cb.id, None, false).await;
}

pub async fn cb_poker_action(state: &AppState, bot: &BotClient, cb: &CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let Some(msg) = &cb.message else { return };
    let chat_id = msg.chat.id;
    let user_id = cb.from.id;

    if data == "poker_help_static" {
        let _ = bot.send_html(chat_id, tutorial_text()).await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }
    if data == "poker_payouts_static" {
        let _ = bot.send_html(chat_id, payout_table_text()).await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
        return;
    }

    if data.starts_with("poker_replay_") {
        let Some(bet) = data.split('_').last().and_then(|s| s.parse::<i64>().ok()) else {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        };
        if !(MIN_BET..=MAX_BET).contains(&bet) {
            let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Некорректная ставка."), true).await;
            return;
        }
        let full_name = escape_html(&cb.from.full_name());
        let Ok(udata) = state
            .user_mgr
            .get_user_data(chat_id, user_id, Some(&full_name), cb.from.username.as_deref())
            .await
        else {
            return;
        };
        if udata
            .get("is_banned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let _ = bot
                .answer_callback_query(&cb.id, Some("⛔ Вы заблокированы."), true)
                .await;
            return;
        }
        let active = get_active_diseases(&state.db, &state.cache, &state.user_mgr, chat_id, user_id, Some(&udata)).await;
        if active.iter().any(|d| d == "gonorrhea") {
            let _ = bot
                .answer_callback_query(&cb.id, Some("🦠 Крупье брезгует вами! Лечитесь."), true)
                .await;
            return;
        }
        let bal = udata.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
        if (bal as i128) - (bet as i128) < (CREDIT_LIMIT as i128) {
            let _ = bot
                .answer_callback_query(&cb.id, Some("💳 Недостаточно средств для повтора."), true)
                .await;
            return;
        }
        let _ = bot.delete_message(chat_id, msg.message_id).await;
        let mut synthetic = msg.clone();
        synthetic.from = Some(cb.from.clone());
        ask_casino_confirmation(bot, &synthetic, "poker", bet, None).await;
        let _ = bot
            .answer_callback_query(&cb.id, Some("🔁 Готовим новую раздачу..."), false)
            .await;
        return;
    }

    // Active game checks
    let Some(existing_owner) = state
        .active_poker_games
        .get(&(chat_id, user_id))
        .map(|s| s.user_id)
    else {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("⚠️ Эта игра устарела или завершена.\nНачните новую: /poker [ставка]"),
                true,
            )
            .await;
        return;
    };
    if existing_owner != user_id {
        let _ = bot
            .answer_callback_query(&cb.id, Some("Это не ваша игра!"), true)
            .await;
        return;
    }

    if let Some(raw) = data.strip_prefix("poker_hold_") {
        let Some((gid, idx_str)) = raw.rsplit_once('_') else {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        };
        let Some(index) = idx_str.parse::<usize>().ok().filter(|&i| i < HAND_SIZE) else {
            let _ = bot.answer_callback_query(&cb.id, None, false).await;
            return;
        };
        let hold_res = {
            let Some(mut sess) = state.active_poker_games.get_mut(&(chat_id, user_id)) else {
                return;
            };
            if sess.game_id != gid {
                None
            } else {
                let is_held_now = if let Some(pos) = sess.held_indices.iter().position(|&x| x == index) {
                    sess.held_indices.remove(pos);
                    false
                } else {
                    sess.held_indices.push(index);
                    sess.held_indices.sort_unstable();
                    true
                };
                let cnt = sess.held_indices.len();
                let status = if cnt == 0 {
                    "🔄 Все карты будут сброшены — полная замена руки.".to_string()
                } else if cnt == HAND_SIZE {
                    "🔒 Все 5 карт удержаны — замены не будет.".to_string()
                } else {
                    format!(
                        "🔒 Удержано: <b>{cnt}/5</b>. Заменим <b>{}</b> карт(ы).",
                        HAND_SIZE - cnt
                    )
                };
                let scr = game_screen_text(
                    &sess.cards,
                    &sess.held_indices,
                    &sess.full_name,
                    sess.bet,
                    &status,
                    false,
                );
                let kb = poker_keyboard(&sess.game_id, &sess.held_indices);
                Some((scr, kb, is_held_now))
            }
        };
        let Some((screen, kb, is_held_now)) = hold_res else {
            let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Эта партия устарела."), true).await;
            return;
        };
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(chat_id, msg.message_id, screen).markup(Some(kb)),
            )
            .await;
        let toast = if is_held_now {
            format!("🔒 Карта {} удержана.", index + 1)
        } else {
            format!("🔄 Карта {} будет сброшена.", index + 1)
        };
        let _ = bot
            .answer_callback_query(&cb.id, Some(&toast), false)
            .await;
    } else if let Some(gid) = data.strip_prefix("poker_reset_") {
        let res = {
            let Some(mut sess) = state.active_poker_games.get_mut(&(chat_id, user_id)) else {
                return;
            };
            if sess.game_id != gid {
                None
            } else {
                sess.held_indices.clear();
                Some((
                    game_screen_text(
                        &sess.cards,
                        &[],
                        &sess.full_name,
                        sess.bet,
                        "↺ Все метки сняты. Выберите карты заново.",
                        true,
                    ),
                    poker_keyboard(&sess.game_id, &[]),
                ))
            }
        };
        let Some((screen, kb)) = res else {
            let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Эта партия устарела."), true).await;
            return;
        };
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(chat_id, msg.message_id, screen).markup(Some(kb)),
            )
            .await;
        let _ = bot
            .answer_callback_query(&cb.id, Some("❌ Все Hold-метки сняты."), false)
            .await;
    } else if let Some(gid) = data.strip_prefix("poker_hint_") {
        let res = {
            let Some(sess) = state.active_poker_games.get(&(chat_id, user_id)) else {
                return;
            };
            if sess.game_id != gid {
                None
            } else {
                let hint = get_smart_hint(&sess.cards);
                Some((
                    game_screen_text(
                        &sess.cards,
                        &sess.held_indices,
                        &sess.full_name,
                        sess.bet,
                        &hint,
                        true,
                    ),
                    poker_keyboard(&sess.game_id, &sess.held_indices),
                ))
            }
        };
        let Some((screen, kb)) = res else {
            let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Эта партия устарела."), true).await;
            return;
        };
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(chat_id, msg.message_id, screen).markup(Some(kb)),
            )
            .await;
        let _ = bot
            .answer_callback_query(&cb.id, Some("💡 Подсказка от крупье!"), false)
            .await;
    } else if data.starts_with("poker_help_") || data.starts_with("poker_payouts_") {
        let gid = state
            .active_poker_games
            .get(&(chat_id, user_id))
            .map(|s| s.game_id.clone())
            .unwrap_or_default();
        let kb = InlineKeyboardBuilder::new()
            .button("↩️ Вернуться к игре", format!("poker_back_{gid}"))
            .as_markup();
        let body = if data.starts_with("poker_help_") {
            tutorial_text()
        } else {
            payout_table_text()
        };
        let _ = bot
            .edit_message_text(EditMessageTextParams::new(chat_id, msg.message_id, body).markup(Some(kb)))
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    } else if let Some(gid) = data.strip_prefix("poker_back_") {
        let res = {
            let Some(sess) = state.active_poker_games.get(&(chat_id, user_id)) else {
                return;
            };
            if sess.game_id != gid {
                None
            } else {
                Some((
                    game_screen_text(
                        &sess.cards,
                        &sess.held_indices,
                        &sess.full_name,
                        sess.bet,
                        "🎯 Продолжайте игру — выберите карты для удержания.",
                        true,
                    ),
                    poker_keyboard(&sess.game_id, &sess.held_indices),
                ))
            }
        };
        let Some((screen, kb)) = res else {
            let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Эта партия устарела."), true).await;
            return;
        };
        let _ = bot
            .edit_message_text(
                EditMessageTextParams::new(chat_id, msg.message_id, screen).markup(Some(kb)),
            )
            .await;
        let _ = bot.answer_callback_query(&cb.id, None, false).await;
    } else if let Some(gid) = data.strip_prefix("poker_draw_") {
        let Some((_, sess)) = state
            .active_poker_games
            .remove_if(&(chat_id, user_id), |_, s| s.game_id == gid)
        else {
            let _ = bot.answer_callback_query(&cb.id, Some("⚠️ Эта партия устарела."), true).await;
            return;
        };
        if sess.held_indices.len() < HAND_SIZE {
            let visual: Vec<&str> = (0..HAND_SIZE)
                .map(|i| {
                    if sess.held_indices.contains(&i) {
                        "🔒"
                    } else {
                        "🂠"
                    }
                })
                .collect();
            let _ = bot
                .edit_message_text(EditMessageTextParams::new(
                    chat_id,
                    msg.message_id,
                    format!("🎴 <b>Крупье меняет карты...</b>\n{}", visual.join("  ")),
                ))
                .await;
            tokio::time::sleep(Duration::from_millis(300)).await;
        }

        let target_chance = state
            .chances
            .get_user_win_chance(
                &state.config,
                &state.db,
                &state.cache,
                &state.user_mgr,
                chat_id,
                user_id,
                "poker",
                -1,
            )
            .await;
        let is_creator = state.config.creator_ids.contains(&user_id);
        let target_win: Option<bool> = if is_creator {
            Some(true)
        } else if target_chance != -1 {
            let roll = {
                let mut rng = rand::thread_rng();
                rng.gen_range(1..=100)
            };
            Some(roll <= target_chance)
        } else {
            None
        };

        let (final_cards, combination, mult) = if let Some(tw) = target_win {
            let mut chosen_cards = redraw_cards(&sess.cards, &sess.held_indices);
            let mut chosen_combo = evaluate_hand(&chosen_cards);
            let mut chosen_mult = payout_multiplier(chosen_combo);
            for _ in 0..100 {
                let ok = (tw && chosen_mult > 0) || (!tw && chosen_mult == 0);
                if ok {
                    break;
                }
                chosen_cards = redraw_cards(&sess.cards, &sess.held_indices);
                chosen_combo = evaluate_hand(&chosen_cards);
                chosen_mult = payout_multiplier(chosen_combo);
            }
            (chosen_cards, chosen_combo, chosen_mult)
        } else {
            let c = redraw_cards(&sess.cards, &sess.held_indices);
            let comb = evaluate_hand(&c);
            let m = payout_multiplier(comb);
            (c, comb, m)
        };

        let highlight = get_winning_card_indices(&final_cards, combination);
        let win_amount = if mult > 0 { sess.bet * mult } else { 0 };
        if win_amount > 0 {
            let _ = state
                .user_mgr
                .update_user_balance(chat_id, user_id, win_amount, None)
                .await;
        }
        let st = update_stats(state, user_id, combination, win_amount);
        let wr = if st.games > 0 {
            (st.wins as f64 / st.games as f64) * 100.0
        } else {
            0.0
        };
        let stats_block = format!(
            "\n📊 <b>Ваша статистика:</b>\n  • Игр сыграно: <b>{}</b>\n  • Побед: <b>{}</b> ({wr:.0}%)\n  • Лучшая рука: {}\n  • Макс. выигрыш: <b>{}</b> сыр.\n",
            st.games,
            st.wins,
            combo_display(&st.best),
            format_spaces(st.biggest_win)
        );

        let result_text = if mult > 0 {
            let mega = if mult >= MEGA_WIN_MULTIPLIER {
                "\n🎆🎆🎆 <b>МЕГА-ВЫИГРЫШ!</b> 🎆🎆🎆"
            } else {
                ""
            };
            format!(
                "\n🎉 <b>ПОБЕДА!</b> 🎉\n\
                 {SEPARATOR_LINE}\n\
                 🏆 Комбинация: <b>{}</b>\n\
                 📋 <i>{}</i>\n\
                 ✖️ Множитель: <b>x{mult}</b>\n\
                 💰 Выигрыш: <b>+{}</b> сыроежек!{mega}\n",
                combo_display(combination),
                combo_description(combination),
                format_spaces(win_amount)
            )
        } else {
            format!(
                "\n💔 <b>Не повезло...</b>\n\
                 {SEPARATOR_LINE}\n\
                 🃏 Итоговая рука: <b>{}</b>\n\
                 📋 <i>{}</i>\n\
                 💸 Потеряно: <b>-{}</b> сыроежек\n\
                 🍀 Не сдавайтесь — удача рядом!\n",
                combo_display(combination),
                combo_description(combination),
                format_spaces(sess.bet)
            )
        };

        let header = format!(
            "🎰 <b>ВИДЕОПОКЕР</b> · <i>Финал партии</i> 🎰\n\
             {DOUBLE_LINE}\n\
             👤 <b>Игрок:</b> {}\n\
             💰 <b>Ставка:</b> {} сыр.\n\
             {SEPARATOR_LINE}",
            sess.full_name,
            format_spaces(sess.bet)
        );
        let body = render_card_list(&final_cards, &sess.held_indices, &highlight);
        let final_text = format!("{header}\n{body}\n{result_text}{stats_block}");

        let kb = InlineKeyboardBuilder::new()
            .button(
                format!("🔁 Сыграть ещё (ставка {})", format_spaces(sess.bet)),
                format!("poker_replay_{}", sess.bet),
            )
            .button("📖 Правила игры", "poker_help_static")
            .button("💰 Таблица выплат", "poker_payouts_static")
            .adjust_rows(&[1, 2])
            .as_markup();

        if bot
            .edit_message_text(
                EditMessageTextParams::new(chat_id, msg.message_id, &final_text)
                    .markup(Some(kb.clone())),
            )
            .await
            .is_err()
        {
            let _ = bot
                .send_message(SendMessageParams::new(chat_id, final_text).markup(Some(kb)))
                .await;
        }
        let toast = if win_amount > 0 {
            format!("🏆 +{} сыр.", format_spaces(win_amount))
        } else {
            "💔 Не в этот раз...".to_string()
        };
        let _ = bot
            .answer_callback_query(&cb.id, Some(&toast), false)
            .await;
    } else {
        let _ = bot
            .answer_callback_query(
                &cb.id,
                Some("⚠️ Эта игра устарела или завершена.\nНачните новую: /poker [ставка]"),
                true,
            )
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_all_poker_hands() {
        let rf = vec![
            Card::new("10", "♠"),
            Card::new("J", "♠"),
            Card::new("Q", "♠"),
            Card::new("K", "♠"),
            Card::new("A", "♠"),
        ];
        assert_eq!(evaluate_hand(&rf), "Royal Flush");

        let sf = vec![
            Card::new("5", "♥"),
            Card::new("6", "♥"),
            Card::new("7", "♥"),
            Card::new("8", "♥"),
            Card::new("9", "♥"),
        ];
        assert_eq!(evaluate_hand(&sf), "Straight Flush");

        let wheel = vec![
            Card::new("A", "♠"),
            Card::new("2", "♥"),
            Card::new("3", "♦"),
            Card::new("4", "♣"),
            Card::new("5", "♠"),
        ];
        assert_eq!(evaluate_hand(&wheel), "Straight");

        let fh = vec![
            Card::new("Q", "♠"),
            Card::new("Q", "♥"),
            Card::new("Q", "♦"),
            Card::new("7", "♣"),
            Card::new("7", "♠"),
        ];
        assert_eq!(evaluate_hand(&fh), "Full House");

        let jb = vec![
            Card::new("J", "♠"),
            Card::new("J", "♥"),
            Card::new("2", "♦"),
            Card::new("5", "♣"),
            Card::new("9", "♠"),
        ];
        assert_eq!(evaluate_hand(&jb), "Jacks or Better");
        assert_eq!(get_winning_card_indices(&jb, "Jacks or Better"), HashSet::from([0, 1]));
        assert!(get_smart_hint(&jb).contains("Пара <b>J</b>"));
    }
}
