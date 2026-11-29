use std::sync::Arc;

use kazik_tg::{parse_command, CallbackQuery, Message, Update};

use crate::bunker;
use crate::casino_utils::handle_cas_cancel;
use crate::diseases::{cmd_heal, cmd_std};
use crate::handlers::{
    admin, admin_dashboard, admin_debts, admin_pm, bank, battle_pass, cards_system, casino_basic,
    casino_cards, catch_all, chat_stats, contracts, court, crash, creator, crypto, cups, duels,
    economy, economy_features, escort, feedback, group_management, hunger_games, inventory,
    jackpot, loans, pets, pm_sync, poker, prestige_handlers, profile, promo, rp_clans, rps,
    season_events, shop, skills, stocks,
};
use crate::log_system;
use crate::middleware::{run_callback_middlewares, run_message_middlewares};
use crate::seasons::{cmd_force_season_rotate, cmd_hard_wipe, cmd_season, cmd_set_season};
use crate::state::AppState;
use crate::v2::router::{cmd_v2, start_v2_deeplink};

pub struct Dispatcher {
    state: Arc<AppState>,
}

impl Dispatcher {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }

    pub fn state(&self) -> &Arc<AppState> {
        &self.state
    }

    pub async fn handle_update(&self, update: Update) {
        if let Some(msg) = update.message {
            self.handle_message(msg).await;
        } else if let Some(cb) = update.callback_query {
            self.handle_callback(cb).await;
        }
    }

    async fn handle_message(&self, msg: Message) {
        if !run_message_middlewares(&self.state, &self.state.bot, &msg).await {
            return;
        }

        let text = msg.content_text().trim();
        let lower_pre = text.to_lowercase();

        // Global /cancel / "отмена" for active admin FSM sessions
        if lower_pre == "/cancel"
            || lower_pre.starts_with("/cancel ")
            || lower_pre.starts_with("/cancel@")
            || lower_pre == "отмена"
        {
            if admin_dashboard::cmd_cancel(&self.state, &self.state.bot, &msg).await {
                return;
            }
        }

        // Active AdminPanel FSM text input (before slash/text catchers except /cancel)
        if admin_dashboard::handle_admin_fsm_message(&self.state, &self.state.bot, &msg).await {
            return;
        }

        if let Some((cmd, args)) = parse_command(text) {
            match cmd.as_str() {
                "start" => {
                    if bunker::handlers::try_start_deeplink(&self.state, &self.state.bot, &msg, args).await {
                        return;
                    }
                    if !args.is_empty() && start_v2_deeplink(&self.state, &msg, args).await {
                        return;
                    }
                    economy::cmd_start(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "v2" | "kazik" => {
                    cmd_v2(&self.state, &msg, args).await;
                    return;
                }
                "season" | "сезон" => {
                    cmd_season(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "set_season" | "start_season_1" => {
                    cmd_set_season(&self.state, &self.state.bot, &msg, &cmd, args).await;
                    return;
                }
                "force_season_rotate" => {
                    cmd_force_season_rotate(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "hard_wipe" => {
                    cmd_hard_wipe(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "help" => {
                    economy::cmd_help(&self.state.bot, &msg).await;
                    return;
                }
                "balance" => {
                    economy::cmd_balance(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "pay" => {
                    economy::cmd_pay(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "bonus" => {
                    economy::cmd_bonus(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "work" => {
                    economy::cmd_work(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "crime" => {
                    economy::cmd_crime(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "profile" => {
                    profile::cmd_profile(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "dice" => {
                    casino_basic::cmd_dice(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "slots" => {
                    casino_basic::cmd_slots(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "roulette" => {
                    casino_basic::cmd_roulette(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "bj" | "blackjack" => {
                    casino_cards::cmd_blackjack(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "baccarat" => {
                    casino_cards::cmd_baccarat(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "craps" => {
                    casino_cards::cmd_craps(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "rps" => {
                    rps::cmd_rps(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "rps_stats" => {
                    rps::cmd_rps_stats(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "rps_reset" => {
                    rps::cmd_rps_reset(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "cups" => {
                    cups::cmd_cups(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "cups_stats" => {
                    cups::cmd_cups_stats(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "cups_top" => {
                    cups::cmd_cups_top(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "cups_help" => {
                    cups::cmd_cups_help(&self.state.bot, &msg).await;
                    return;
                }
                "jackpot" | "джекпот" | "pot" | "пот" | "банк_игра" | "куш" | "складчина" => {
                    jackpot::cmd_jackpot(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "duel" | "дуэль" => {
                    duels::cmd_duel(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "poker" => {
                    poker::cmd_poker(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "crash" => {
                    crash::cmd_crash(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "crash_stats" => {
                    crash::cmd_crash_stats(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "crash_history" => {
                    crash::cmd_crash_history(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "crash_achievements" => {
                    crash::cmd_crash_achievements(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "crash_ach_top" => {
                    crash::cmd_crash_ach_top(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "crash_top" => {
                    crash::cmd_crash_top(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "crash_themes" => {
                    crash::cmd_crash_themes(&self.state.bot, &msg).await;
                    return;
                }
                "shop" | "магазин" => {
                    shop::cmd_shop(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "inv" | "inventory" | "инвентарь" => {
                    inventory::cmd_inventory(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "skills" | "навыки" => {
                    skills::cmd_skills(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "pets" | "питомцы" => {
                    pets::cmd_pets(&self.state.bot, &msg).await;
                    return;
                }
                "buypet" => {
                    pets::cmd_buypet(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "feed" => {
                    pets::cmd_feed(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "createpromo" => {
                    promo::cmd_createpromo(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "promo" => {
                    promo::cmd_promo(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "prestige" | "перерождение" => {
                    prestige_handlers::cmd_prestige(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "steal" | "украсть" => {
                    economy_features::cmd_steal(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "bank" => {
                    bank::cmd_bank(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "bankrate" => {
                    bank::cmd_bank_rate(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "bank_offshore" => {
                    bank::cmd_bank_offshore(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "bank_stats" | "bankstats" | "банкстат" | "банк_стат" => {
                    bank::cmd_bank_stats(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "bank_guide" | "bankguide" | "банкгайд" | "банк_гайд" => {
                    bank::cmd_bank_guide(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "pay_rent" | "payrent" | "продлить_аренду" | "оплатить_аренду" => {
                    bank::cmd_pay_rent(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "incass" => {
                    bank::cmd_incass(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "credit" => {
                    loans::cmd_credit(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "debts" => {
                    loans::cmd_my_debts(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "score" => {
                    loans::cmd_credit_score(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "calc" => {
                    loans::cmd_loan_calculator(&self.state.bot, &msg, args).await;
                    return;
                }
                "issued" => {
                    loans::cmd_issued_loans(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "top_escort" => {
                    escort::cmd_top_escort(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "marry" => {
                    rp_clans::cmd_marry(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "gift" => {
                    rp_clans::cmd_gift(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "divorce" => {
                    rp_clans::cmd_divorce(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "clan" | "клан" => {
                    rp_clans::cmd_clan(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "beach_spin" => {
                    season_events::cmd_beach_spin(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "summer_case" => {
                    season_events::cmd_summer_case(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "resort_invest" => {
                    season_events::cmd_resort_invest(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "autumn_spin" | "rain_spin" | "cozy_spin" => {
                    season_events::cmd_autumn_spin(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "cozy_case" | "autumn_case" => {
                    season_events::cmd_cozy_case(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "tea" | "чай" | "cozy" => {
                    season_events::cmd_tea(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "vhs_spin" | "tv_spin" | "static_spin" => {
                    season_events::cmd_vhs_spin(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "vhs_case" | "analog_case" | "tape_case" => {
                    season_events::cmd_vhs_case(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "tape" | "кассета" | "пленка" | "плёнка" | "vhs" | "watch_tape" => {
                    season_events::cmd_tape(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "banya_case" | "bath_case" => {
                    season_events::cmd_banya_case(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "banya_spin" => {
                    season_events::cmd_banya_spin(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "banya_dictor" | "bath_dictor" => {
                    season_events::cmd_banya_dictor(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "banya_craft" | "dictor_craft" | "upgrade_dictor" => {
                    season_events::cmd_banya_craft(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "give_dictor" | "grant_dictor" => {
                    season_events::cmd_give_dictor(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "ny_spin" | "newyear_spin" => {
                    season_events::cmd_ny_spin(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "ny_case" | "gift_case" => {
                    season_events::cmd_ny_case(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "mandarin" | "мандарин" | "olivie" => {
                    season_events::cmd_mandarin(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "зппп" => {
                    cmd_std(
                        &self.state.config,
                        &self.state.db,
                        &self.state.cache,
                        &self.state.user_mgr,
                        &self.state.bot,
                        &msg,
                    )
                    .await;
                    return;
                }
                "heal" => {
                    if msg.from.as_ref().is_some_and(|u| self.state.config.creator_ids.contains(&u.id))
                        && (!args.trim().is_empty() || msg.reply_to_message.is_some())
                    {
                        creator::cmd_creator_heal(&self.state, &self.state.bot, &msg, args).await;
                        return;
                    }
                    cmd_heal(
                        &self.state.db,
                        &self.state.cache,
                        &self.state.user_mgr,
                        &self.state.bot,
                        &msg,
                    )
                    .await;
                    return;
                }
                "cure" => {
                    cmd_heal(
                        &self.state.db,
                        &self.state.cache,
                        &self.state.user_mgr,
                        &self.state.bot,
                        &msg,
                    )
                    .await;
                    return;
                }
                "вылечить" | "лечить" | "админ_хил" => {
                    creator::cmd_creator_heal(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "infect" | "заразить" => {
                    creator::cmd_creator_infect(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "криптосыроежка" | "crypto" => {
                    crypto::cmd_crypto_main(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "createcoin" => {
                    crypto::cmd_create_coin(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "cr_send" => {
                    crypto::cmd_cr_send(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "cr_crash" => {
                    crypto::cmd_cr_crash(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "cr_price" => {
                    crypto::cmd_cr_price(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "cr_delcoin" => {
                    crypto::cmd_cr_delcoin(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "stocks" => {
                    stocks::cmd_stocks(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "free_case" | "freecase" | "bonus_case" | "bonuscase" | "daily_case"
                | "бесплатный_кейс" | "бесплатныйкейс" | "бк" | "бонусный_кейс"
                | "бонусныйкейс" => {
                    cards_system::cmd_free_case(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "reset_free_case" | "reset_bc" | "сброс_бк" | "reset_case" => {
                    cards_system::cmd_reset_free_case(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "cases" | "card_shop" | "кейсы" => {
                    cards_system::cmd_cases(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "cards" | "collection" | "карты" | "карточки" => {
                    cards_system::cmd_cards(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "sets" | "сеты" => {
                    cards_system::cmd_sets(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "forge" | "кузница" | "craft" => {
                    cards_system::cmd_forge(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "card_info" | "карта" | "card" => {
                    cards_system::cmd_card_info(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "card_help" | "cards_help" | "гайд_карты" | "помощь_карты" | "карт_гайд" => {
                    cards_system::cmd_card_help(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "card_duel" | "дуэль_карт" | "cduel" => {
                    cards_system::cmd_card_duel(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "bunker" | "bunker123" => {
                    bunker::handlers::cmd_bunker_create(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "bunker_stop" | "bunkerstop" | "stop_bunker" | "stopbunker" => {
                    bunker::handlers::cmd_bunker_stop(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "bunker_board" => {
                    bunker::handlers::cmd_bunker_board(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "фронтмен" | "frontman" => {
                    hunger_games::cmd_assign_frontman(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "убрать_фронтмена" | "remove_frontman" => {
                    hunger_games::cmd_remove_frontman(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "hg_create" => {
                    hunger_games::cmd_hg_create(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "hg_cancel" => {
                    hunger_games::cmd_hg_cancel(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "hg_reset" => {
                    hunger_games::cmd_hg_reset(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "set_judge" => {
                    court::cmd_set_judge(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "remove_judge" => {
                    court::cmd_remove_judge(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "sue" | "court" => {
                    court::cmd_sue(&self.state.bot, &msg, args).await;
                    return;
                }
                "judge" => {
                    court::cmd_judge(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "bp" | "battlepass" | "pass" => {
                    battle_pass::cmd_battlepass(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "quests" | "daily" => {
                    battle_pass::cmd_quests(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "bp_buy" => {
                    battle_pass::cmd_bp_buy(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                // ─── STAGE 6: STATS / FEEDBACK / GROUP / PM_SYNC / ADMIN / CREATOR ───
                "top" | "топ" => {
                    chat_stats::cmd_top(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "rules" | "правила" => {
                    group_management::cmd_get_rules(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "bio" | "био" => {
                    group_management::cmd_set_bio(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "предложение" | "suggest" | "feedback" | "отзыв" => {
                    feedback::cmd_feedback(&self.state, &self.state.bot, &msg, false, args).await;
                    return;
                }
                "баг" | "bug" | "report" | "репорт" => {
                    feedback::cmd_feedback(&self.state, &self.state.bot, &msg, true, args).await;
                    return;
                }
                "новости" | "обновления" | "changelog" | "news" => {
                    feedback::cmd_changelog(&self.state.bot, &msg).await;
                    return;
                }
                "chats" | "link_chat" | "sync" => {
                    pm_sync::cmd_chats_menu(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "setlogchat" => {
                    log_system::cmd_setlogchat(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "reset_game" => {
                    admin_pm::cmd_reset_game(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "admin" | "admin_panel" | "банкиры" => {
                    admin_dashboard::cmd_admin_main(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "broadcast" | "рассылка" => {
                    admin_dashboard::cmd_broadcast(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "мут" => {
                    admin::cmd_mute(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "размут" => {
                    admin::cmd_unmute(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "варн" => {
                    admin::cmd_warn(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "снять_варн" => {
                    admin::cmd_unwarn(&self.state, &self.state.bot, &msg).await;
                    return;
                }
                "add_bank_debt" => { admin_debts::cmd_add_bank_debt(&self.state, &self.state.bot, &msg, args).await; return; }
                "add_user_debt" => { admin_debts::cmd_add_user_debt(&self.state, &self.state.bot, &msg, args).await; return; }
                "clear_debts" => { admin_debts::cmd_clear_debts(&self.state, &self.state.bot, &msg).await; return; }
                "del_bank_debt" => { admin_debts::cmd_del_bank_debt(&self.state, &self.state.bot, &msg).await; return; }
                "del_user_debt" => { admin_debts::cmd_del_user_debt(&self.state, &self.state.bot, &msg, args).await; return; }
                "set_bank_debt" => { admin_debts::cmd_set_bank_debt(&self.state, &self.state.bot, &msg, args).await; return; }
                "set_user_debt" => { admin_debts::cmd_set_user_debt(&self.state, &self.state.bot, &msg, args).await; return; }
                "add_bank_cap" => { admin_debts::cmd_add_bank_cap(&self.state, &self.state.bot, &msg, args).await; return; }
                "view_debts" => { admin_debts::cmd_view_debts(&self.state, &self.state.bot, &msg).await; return; }
                "setbanker" => { creator::cmd_setbanker(&self.state, &self.state.bot, &msg, args).await; return; }
                "delbanker" => { creator::cmd_delbanker(&self.state, &self.state.bot, &msg, args).await; return; }
                "wipe_balances" => { creator::cmd_wipe_balances(&self.state, &self.state.bot, &msg, args).await; return; }
                "addmoney" | "give" => { creator::cmd_addmoney(&self.state, &self.state.bot, &msg, args).await; return; }
                "finduser" | "найти_игрока" | "найти_юзера" => { creator::cmd_find_user(&self.state, &self.state.bot, &msg, args).await; return; }
                "dictors" | "дикторы" | "список_дикторов" => { creator::cmd_dictors_catalog(&self.state.bot, &msg, args).await; return; }
                "giveitem" | "givedictor" | "выдать_предмет" | "выдать_диктора" => { creator::cmd_give_item(&self.state, &self.state.bot, &msg, args).await; return; }
                "givetopdictor" | "топдиктор" | "выдать_топ_диктора" | "лучший_диктор" | "антигравити" | "antigravity" | "topdictor" => {
                    creator::cmd_give_top_dictor(&self.state, &self.state.bot, &msg, args).await;
                    return;
                }
                "givetop5dictors" | "топ5дикторов" | "топ5" => { creator::cmd_give_top5_dictors(&self.state, &self.state.bot, &msg, args).await; return; }
                "setprestige" | "установить_престиж" | "престиж_сет" => { creator::cmd_set_prestige(&self.state, &self.state.bot, &msg, args).await; return; }
                "delitem" | "takeitem" | "забрать_предмет" | "удалить_предмет" => { creator::cmd_del_item(&self.state, &self.state.bot, &msg, args).await; return; }
                "items" | "предметы" | "каталог_вещей" | "вещи" => { creator::cmd_items_catalog(&self.state, &self.state.bot, &msg, args).await; return; }
                "setmoney" => { creator::cmd_setmoney_or_bank(&self.state, &self.state.bot, &msg, args, false).await; return; }
                "setbank" | "установить_банк" => { creator::cmd_setmoney_or_bank(&self.state, &self.state.bot, &msg, args, true).await; return; }
                "givecard" | "выдать_карту" => { creator::cmd_give_card(&self.state, &self.state.bot, &msg, args).await; return; }
                "giveallcards" | "всекарты" | "выдать_все_карты" => { creator::cmd_give_all_cards(&self.state, &self.state.bot, &msg, args).await; return; }
                "ban" => { creator::cmd_ban_toggle(&self.state, &self.state.bot, &msg, true).await; return; }
                "unban" => { creator::cmd_ban_toggle(&self.state, &self.state.bot, &msg, false).await; return; }
                "hide" => { creator::cmd_hide_toggle(&self.state, &self.state.bot, &msg, true).await; return; }
                "show" => { creator::cmd_hide_toggle(&self.state, &self.state.bot, &msg, false).await; return; }
                "setvip" => { creator::cmd_vip_toggle(&self.state, &self.state.bot, &msg, true).await; return; }
                "delvip" => { creator::cmd_vip_toggle(&self.state, &self.state.bot, &msg, false).await; return; }
                "setrole" => { creator::cmd_setrole(&self.state, &self.state.bot, &msg, args).await; return; }
                "delrole" => { creator::cmd_delrole(&self.state, &self.state.bot, &msg, args).await; return; }
                "check_id" => { creator::cmd_check_id(&self.state, &self.state.bot, &msg).await; return; }
                "say" => { creator::cmd_say(&self.state, &self.state.bot, &msg, args).await; return; }
                "rdel" => { creator::cmd_rdel(&self.state, &self.state.bot, &msg, args).await; return; }
                "rban" => { creator::cmd_rban_unban(&self.state, &self.state.bot, &msg, args, true).await; return; }
                "runban" => { creator::cmd_rban_unban(&self.state, &self.state.bot, &msg, args, false).await; return; }
                "getlink" => { creator::cmd_getlink(&self.state, &self.state.bot, &msg, args).await; return; }
                "spy" => { creator::cmd_spy(&self.state, &self.state.bot, &msg, args).await; return; }
                "unspy" => { creator::cmd_unspy(&self.state, &self.state.bot, &msg, args).await; return; }
                "spyall" => { creator::cmd_spyall(&self.state, &self.state.bot, &msg).await; return; }
                "unspyall" => { creator::cmd_unspyall(&self.state, &self.state.bot, &msg).await; return; }
                "allow" => { creator::cmd_allow(&self.state, &self.state.bot, &msg, args).await; return; }
                "disallow" => { creator::cmd_disallow(&self.state, &self.state.bot, &msg, args).await; return; }
                "whitelist" => { creator::cmd_whitelist(&self.state, &self.state.bot, &msg).await; return; }
                "banchat" | "банчата" => { creator::cmd_banchat(&self.state, &self.state.bot, &msg, args).await; return; }
                "unbanchat" | "разбанчата" => { creator::cmd_unbanchat(&self.state, &self.state.bot, &msg, args).await; return; }
                "bannedchats" | "банчаты" => { creator::cmd_bannedchats(&self.state, &self.state.bot, &msg).await; return; }
                "setchance" => { creator::cmd_setchance(&self.state, &self.state.bot, &msg, args).await; return; }
                "info" => { creator::cmd_info(&self.state, &self.state.bot, &msg).await; return; }
                "nalog" => { creator::cmd_nalog(&self.state, &self.state.bot, &msg, args).await; return; }
                "wipe_economy" => { creator::cmd_wipe_economy(&self.state, &self.state.bot, &msg, args).await; return; }
                "lockbot" => { creator::cmd_lockbot(&self.state, &self.state.bot, &msg, args).await; return; }
                "checkadmin" => { creator::cmd_checkadmin(&self.state, &self.state.bot, &msg, args).await; return; }
                "wipe_mid" => { creator::cmd_wipe_mid(&self.state, &self.state.bot, &msg, args).await; return; }
                "execute" => { creator::cmd_execute(&self.state, &self.state.bot, &msg).await; return; }
                "db_backup" => { creator::cmd_db_backup(&self.state, &self.state.bot, &msg).await; return; }
                "db_backups" => { creator::cmd_db_backups(&self.state, &self.state.bot, &msg).await; return; }
                "db_restore" => { creator::cmd_db_restore(&self.state, &self.state.bot, &msg, args).await; return; }
                "chiki_brik" | "чикибрик" | "atyatya" | "атятя" => { creator::cmd_chiki_brik(&self.state, &self.state.bot, &msg, args).await; return; }
                "peredumal" | "передумал" => { creator::cmd_peredumal(&self.state, &self.state.bot, &msg, args).await; return; }
                _ => {}
            }
        }

        let lower = text.to_lowercase();
        let after_cmd = text
            .split_once(char::is_whitespace)
            .map(|(_, a)| a.trim())
            .unwrap_or("");
        if lower.starts_with("ограбить банк") {
            economy::cmd_rob_bank(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower.starts_with("создать банк") {
            let b_name = text
                .splitn(3, char::is_whitespace)
                .nth(2)
                .unwrap_or("")
                .trim();
            bank::cmd_create_bank(&self.state, &self.state.bot, &msg, b_name).await;
            return;
        }
        if matches!(
            lower.as_str(),
            "банк стат" | "банкстат" | "банк статистика" | "банк статы" | "мой банк стат"
        ) || lower.starts_with("банк стат ")
        {
            bank::cmd_bank_stats(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if matches!(
            lower.as_str(),
            "банк гайд" | "гайд банкира" | "гайд банк" | "банкгайд"
        ) {
            bank::cmd_bank_guide(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if matches!(
            lower.as_str(),
            "оплатить аренду" | "продлить аренду" | "аренда оплатить" | "аренда продлить"
        ) {
            bank::cmd_pay_rent(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "аудит" || lower.starts_with("аудит ") || lower.starts_with("аудит\n") {
            bank::cmd_shadow_audit(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower.starts_with("лобби разбан") {
            let rest_arg = text.split_whitespace().nth(2).unwrap_or("");
            bank::cmd_lobby_blacklist(&self.state, &self.state.bot, &msg, true, rest_arg).await;
            return;
        }
        if lower.starts_with("лобби бан") {
            let rest_arg = text.split_whitespace().nth(2).unwrap_or("");
            bank::cmd_lobby_blacklist(&self.state, &self.state.bot, &msg, false, rest_arg).await;
            return;
        }
        if lower == "кредит" || lower.starts_with("кредит ") {
            loans::cmd_credit(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower.starts_with("выплатить") || lower.starts_with("вернуть") {
            loans::cmd_repay(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower.starts_with("мои долги") {
            loans::cmd_my_debts(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower.starts_with("рейтинг") {
            loans::cmd_credit_score(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower.starts_with("калькулятор") {
            loans::cmd_loan_calculator(&self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower.starts_with("выданные кредиты") {
            loans::cmd_issued_loans(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "помощь по кредитам" {
            loans::cmd_loan_help(&self.state.bot, &msg).await;
            return;
        }
        if lower == "договор" || lower.starts_with("договор ") {
            contracts::cmd_contract(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower == "сделка" || lower.starts_with("сделка ") {
            contracts::cmd_deal(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower.starts_with("наследство") {
            contracts::cmd_will(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower.starts_with("нанять") || lower.starts_with("заказать") {
            escort::cmd_rent(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower.starts_with("эскорт") || lower.starts_with("проститут") {
            escort::cmd_offer(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower.starts_with("топ путан") || lower.starts_with("топ эскорт") {
            escort::cmd_top_escort(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "брак" {
            rp_clans::cmd_marry(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower.starts_with("подарок") {
            rp_clans::cmd_gift(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower == "развод" {
            rp_clans::cmd_divorce(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "банк игра" || lower.starts_with("банк игра ") {
            let jp_args = text.splitn(3, char::is_whitespace).nth(2).unwrap_or("");
            jackpot::cmd_jackpot(&self.state, &self.state.bot, &msg, jp_args).await;
            return;
        }
        if lower == "джекпот"
            || lower.starts_with("джекпот ")
            || lower == "пот"
            || lower.starts_with("пот ")
            || lower == "куш"
            || lower.starts_with("куш ")
        {
            jackpot::cmd_jackpot(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower == "вызвать на дуэль"
            || lower.starts_with("вызвать на дуэль ")
            || lower == "дуэль"
            || lower.starts_with("дуэль ")
        {
            let duel_args = if lower.starts_with("вызвать на дуэль") {
                text.split_whitespace().skip(3).collect::<Vec<_>>().join(" ")
            } else {
                after_cmd.to_string()
            };
            rp_clans::cmd_duel(&self.state, &self.state.bot, &msg, &duel_args).await;
            return;
        }
        if lower == "клан" || lower.starts_with("клан ") {
            rp_clans::cmd_clan(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if matches!(lower.as_str(), "инвентарь" | "inv" | "inventory") {
            inventory::cmd_inventory(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "диктор" || lower.starts_with("диктор ") {
            economy_features::cmd_dictor(&self.state.bot, &msg).await;
            return;
        }
        if lower == "украсть" || lower.starts_with("украсть ") {
            economy_features::cmd_steal(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if matches!(
            lower.as_str(),
            "престиж" | "перерождение" | "ранг престижа"
        ) {
            prestige_handlers::cmd_prestige(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "блэкджек" || lower.starts_with("блэкджек ") {
            casino_cards::cmd_blackjack(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower == "крапс" || lower.starts_with("крапс ") {
            casino_cards::cmd_craps(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower.starts_with("бан крипты") {
            crypto::cmd_crypto_ban(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower.starts_with("разбан крипты") {
            crypto::cmd_crypto_unban(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "stocks" {
            stocks::cmd_stocks(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if cards_system::is_free_case_trigger(text) {
            cards_system::cmd_free_case(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower.starts_with("!создать ги") || lower.starts_with("/создать ги") || lower.starts_with("!hg_create") {
            let hg_args = lower
                .strip_prefix("!создать ги")
                .or_else(|| lower.strip_prefix("/создать ги"))
                .or_else(|| lower.strip_prefix("!hg_create"))
                .unwrap_or("")
                .trim();
            hunger_games::cmd_hg_create(&self.state, &self.state.bot, &msg, hg_args).await;
            return;
        }
        if lower.starts_with("!отменить ги") || lower.starts_with("/отменить ги") || lower.starts_with("!hg_cancel") {
            hunger_games::cmd_hg_cancel(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower.starts_with("назначить судью") {
            court::cmd_set_judge(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower.starts_with("снять судью") {
            court::cmd_remove_judge(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "суд" || lower.starts_with("суд ") {
            court::cmd_sue(&self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower == "подать иск" || lower.starts_with("подать иск ") {
            let reason = text.splitn(3, char::is_whitespace).nth(2).unwrap_or("");
            court::cmd_sue(&self.state.bot, &msg, reason).await;
            return;
        }
        if lower.starts_with("приговор") || lower.starts_with("осудить") {
            court::cmd_judge(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        // ─── STAGE 6 TEXT TRIGGERS ───
        if text == "!!!ban" {
            admin::cmd_secret_ban(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if text == "!!!wipe" {
            admin::cmd_secret_wipe(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if text == "!!!admin" || text == "!!!панель" {
            admin_dashboard::cmd_admin_main(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "казнить" {
            creator::cmd_execute(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if admin_pm::handle_creator_pm_text(&self.state, &self.state.bot, &msg).await {
            return;
        }
        if lower.starts_with("!снять варн") || lower.starts_with("/снять варн") {
            admin::cmd_unwarn(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "!мут" || lower.starts_with("!мут ") {
            admin::cmd_mute(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower == "!размут" || lower.starts_with("!размут ") {
            admin::cmd_unmute(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "!варн" || lower.starts_with("!варн ") {
            admin::cmd_warn(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower == "топ" || lower.starts_with("топ ") {
            chat_stats::cmd_top(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower == "!приветствие" || lower.starts_with("!приветствие ") {
            group_management::cmd_welcome_set(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if lower.starts_with("+правила ") {
            let body = text["+правила ".len()..].trim();
            group_management::cmd_add_rules(&self.state, &self.state.bot, &msg, body).await;
            return;
        }
        if lower == "!правила" || lower == "правила" {
            group_management::cmd_get_rules(&self.state, &self.state.bot, &msg).await;
            return;
        }
        if lower == "!заметка" || lower.starts_with("!заметка ") {
            group_management::cmd_note_set(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if text.starts_with('?') && text.len() > 1 {
            group_management::cmd_note_get(&self.state, &self.state.bot, &msg, text).await;
            return;
        }
        if lower == "антилинк вкл" {
            group_management::cmd_toggle_antilink(&self.state, &self.state.bot, &msg, true).await;
            return;
        }
        if lower == "антилинк выкл" {
            group_management::cmd_toggle_antilink(&self.state, &self.state.bot, &msg, false).await;
            return;
        }
        if lower == "антивойс вкл" {
            group_management::cmd_toggle_antivoice(&self.state, &self.state.bot, &msg, true).await;
            return;
        }
        if lower == "антивойс выкл" {
            group_management::cmd_toggle_antivoice(&self.state, &self.state.bot, &msg, false).await;
            return;
        }
        if lower == "!bio" || lower.starts_with("!bio ") || lower == "био" || lower.starts_with("био ") {
            group_management::cmd_set_bio(&self.state, &self.state.bot, &msg, after_cmd).await;
            return;
        }
        if rp_clans::try_handle_rp_or_karma(&self.state, &self.state.bot, &msg).await {
            return;
        }

        catch_all::handle_catch_all(&self.state, &msg).await;
    }

    async fn handle_callback(&self, cb: CallbackQuery) {
        if !run_callback_middlewares(&self.state, &self.state.bot, &cb).await {
            return;
        }
        let data = cb.data.as_deref().unwrap_or("");
        if data.starts_with("claim_bonus_") {
            economy::cb_claim_bonus(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("work_btn_") {
            economy::cb_work_btn(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("crime_btn_") {
            economy::cb_crime_btn(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cas_cancel") {
            handle_cas_cancel(&self.state.bot, &cb).await;
        } else if data.starts_with("cas_conf_dice_") {
            casino_basic::cb_dice_confirm(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cas_conf_slots_") {
            casino_basic::cb_slots_confirm(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cas_conf_roulette_") {
            casino_basic::cb_roulette_confirm(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cas_conf_blackjack_") {
            casino_cards::cb_blackjack_confirm(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("bj_hit_") || data.starts_with("bj_stand_") {
            casino_cards::cb_blackjack_action(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cas_conf_baccarat_") {
            casino_cards::cb_baccarat_confirm(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cas_conf_craps_") {
            casino_cards::cb_craps_confirm(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cas_conf_rps_") {
            rps::cb_rps_confirm(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("rpsP:") {
            rps::cb_rps_play(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("rpsA:") {
            rps::cb_rps_again(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("rpsS:") {
            rps::cb_rps_stats(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cas_conf_cups_") {
            cups::cb_cups_confirm(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cups_diff|") {
            cups::cb_cups_diff(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cups_cancel|") {
            cups::cb_cups_cancel(&self.state.bot, &cb).await;
        } else if data.starts_with("cups_pick|") {
            cups::cb_cups_pick(&self.state.bot, &cb).await;
        } else if data.starts_with("cups_again|") {
            cups::cb_cups_again(&self.state, &self.state.bot, &cb).await;
        } else if data == "cups_noop" {
            let _ = self.state.bot.answer_callback_query(&cb.id, None, false).await;
        } else if data == "cups_balance" {
            cups::cb_cups_balance(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cups|") {
            cups::cb_cups_choice(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("jp_bet_") {
            jackpot::cb_jp_bet(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("jp_allin_") {
            jackpot::cb_jp_allin(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("jp_roll_") {
            jackpot::cb_jp_roll(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("jp_cancel_") {
            jackpot::cb_jp_cancel(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("jp_new_") {
            jackpot::cb_jp_new(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("duel_accept:") {
            duels::cb_duel_accept(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("duel_decline:") {
            duels::cb_duel_decline(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cas_conf_poker_") {
            poker::cb_poker_confirm(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("poker_") {
            poker::cb_poker_action(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cas_conf_crash_") {
            crash::cb_crash_confirm(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("crash_cashout_") {
            crash::cb_crash_cashout(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("crash_auto_off_") {
            crash::cb_crash_auto_off(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("crash_preset_") {
            crash::cb_crash_preset(&self.state, &self.state.bot, &cb).await;
        } else if data == "crash_cancel"
            || data == "crash_close"
            || data == "crash_noop"
            || data.starts_with("crash_theme_")
            || data.starts_with("crash_auto_")
            || data.starts_with("crash_back_")
            || data.starts_with("crash_replay_")
        {
            crash::cb_crash_simple_nav(&self.state, &self.state.bot, &cb).await;
        } else if data == "crash_my_stats"
            || data == "crash_history"
            || data.starts_with("crash_ach_")
        {
            crash::cb_crash_info(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("shop_")
            || data.starts_with("buy_")
            || data.starts_with("sell_")
        {
            shop::handle_shop_callback(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("inv_") {
            inventory::handle_inventory_callback(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("open_free_case_cb")
            || data.starts_with("card_")
            || data.starts_with("cduel_")
        {
            cards_system::handle_cards_callback(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("cr_dictors_p_") {
            creator::cb_dictors_page(&self.state.bot, &cb).await;
        } else if data.starts_with("cr_itc_") {
            creator::cb_items_catalog(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("crypto_") || data.starts_with("cr_") {
            crypto::handle_crypto_callback(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("sync_set_") || data == "sync_refresh" {
            pm_sync::cb_pm_sync(&self.state, &self.state.bot, &cb).await;
        } else if admin_dashboard::handle_admin_callback(&self.state, &self.state.bot, &cb).await {
            return;
        } else if data.starts_with("stk_") {
            stocks::handle_stocks_callback(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("bnk:") {
            bunker::handlers::handle_bunker_callback(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("hg_") {
            hunger_games::handle_hg_callback(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("bp:") {
            battle_pass::handle_bp_callback(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("prestige_") {
            prestige_handlers::handle_prestige_callback(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("bstat_") {
            bank::cb_bank_stats(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("bshabby_") {
            bank::cb_shabby_bank(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("incass_") {
            bank::cb_incass(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("bk_yes_") || data.starts_with("bk_no_") {
            loans::cb_bank_loan(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("deal_yes_") || data.starts_with("deal_no_") {
            contracts::cb_deal(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("esc_yes_") || data.starts_with("esc_no_") {
            escort::cb_escort(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("marry_") {
            rp_clans::cb_marry(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("duelinv_") {
            rp_clans::cb_duel_inv(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("tduel_") {
            rp_clans::cb_tactical_duel(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("claninv_") {
            rp_clans::cb_clan_inv(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("vhs_case_do_") {
            season_events::cb_vhs_case_do(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("banya_case_do_") {
            season_events::cb_banya_case_do(&self.state, &self.state.bot, &cb).await;
        } else if data.starts_with("banya_craft_") {
            season_events::cb_banya_craft(&self.state, &self.state.bot, &cb).await;
        } else {
            let _ = self
                .state
                .bot
                .answer_callback_query(&cb.id, None, false)
                .await;
        }
    }
}
