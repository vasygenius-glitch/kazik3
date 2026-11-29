use serde::{Deserialize, Serialize};

pub const BASE_CURRENCY: &str = "Сыроежки";
pub const BOT_BASE_COST: i64 = 100;
pub const BOT_COST_MULTIPLIER: f64 = 1.15;
pub const BOT_INCOME_RATE: i64 = 2;

pub const SERVER_BASE_COST: i64 = 1000;
pub const SERVER_COST_MULTIPLIER: f64 = 1.5;
pub const SERVER_BOT_CAPACITY: i64 = 5;

pub const CLICK_BASE_VALUE: i64 = 1;
pub const FEED_COST: i64 = 50;
pub const SANITY_HEAL_COST: i64 = 150;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpgState {
    pub balance: i64,
    pub currency: String,
    pub bots: i64,
    pub servers: i64,
    pub click_power: i64,
    pub hunger: f64,
    pub energy: f64,
    pub sanity: f64,
    pub horror_level: i64,
    pub total_clicks: i64,
    pub total_earned: i64,
}

pub fn calculate_bot_price(owned_bots: i64) -> i64 {
    if owned_bots < 0 {
        return BOT_BASE_COST;
    }
    ((BOT_BASE_COST as f64) * BOT_COST_MULTIPLIER.powi(owned_bots as i32)).round() as i64
}

pub fn calculate_server_price(owned_servers: i64) -> i64 {
    if owned_servers < 0 {
        return SERVER_BASE_COST;
    }
    ((SERVER_BASE_COST as f64) * SERVER_COST_MULTIPLIER.powi(owned_servers as i32)).round() as i64
}

pub fn init_game_state(balance: i64) -> RpgState {
    RpgState {
        balance: balance.max(0),
        currency: BASE_CURRENCY.to_string(),
        bots: 0,
        servers: 1,
        click_power: 1,
        hunger: 0.0,
        energy: 100.0,
        sanity: 100.0,
        horror_level: 0,
        total_clicks: 0,
        total_earned: 0,
    }
}

pub fn process_click(state: &mut RpgState) -> i64 {
    if state.energy <= 0.0 {
        return 0;
    }
    let multiplier = if state.sanity < 30.0 {
        2.0 + (state.horror_level as f64) * 0.1
    } else {
        1.0
    };
    let earned = ((state.click_power as f64) * (CLICK_BASE_VALUE as f64) * multiplier) as i64;
    let earned = earned.max(1);

    state.balance += earned;
    state.total_earned += earned;
    state.total_clicks += 1;
    state.energy = (state.energy - 2.0).max(0.0);
    state.hunger = (state.hunger + 1.0).min(100.0);

    if state.sanity < 50.0 && state.total_clicks % 5 == 0 {
        state.horror_level = (state.horror_level + 1).min(10);
    }
    earned
}

pub fn buy_bot(state: &mut RpgState) -> (bool, String) {
    let cost = calculate_bot_price(state.bots);
    let max_capacity = state.servers * SERVER_BOT_CAPACITY;
    if state.bots >= max_capacity {
        return (false, "Недостаточно серверов для размещения новых ботов".to_string());
    }
    if state.balance < cost {
        return (false, format!("Недостаточно валюты {BASE_CURRENCY}"));
    }
    state.balance -= cost;
    state.bots += 1;
    (true, "Успешно куплен бот".to_string())
}

pub fn buy_server(state: &mut RpgState) -> (bool, String) {
    let cost = calculate_server_price(state.servers);
    if state.balance < cost {
        return (false, format!("Недостаточно валюты {BASE_CURRENCY}"));
    }
    state.balance -= cost;
    state.servers += 1;
    (true, "Успешно куплен сервер".to_string())
}

pub fn feed_pig(state: &mut RpgState) -> (bool, String) {
    if state.balance < FEED_COST {
        return (false, format!("Недостаточно валюты {BASE_CURRENCY}"));
    }
    if state.hunger == 0.0 && state.energy == 100.0 {
        return (false, "Свинка не голодна и полна сил".to_string());
    }
    state.balance -= FEED_COST;
    state.hunger = (state.hunger - 40.0).max(0.0);
    state.energy = (state.energy + 30.0).min(100.0);
    (true, "Свинка накормлена".to_string())
}

pub fn heal_sanity(state: &mut RpgState) -> (bool, String) {
    if state.balance < SANITY_HEAL_COST {
        return (false, format!("Недостаточно валюты {BASE_CURRENCY}"));
    }
    if state.sanity >= 100.0 {
        return (false, "Психика полностью стабильна".to_string());
    }
    state.balance -= SANITY_HEAL_COST;
    state.sanity = (state.sanity + 50.0).min(100.0);
    state.horror_level = (state.horror_level - 2).max(0);
    (true, "Психическое здоровье восстановлено".to_string())
}

pub fn tick_economy(state: &mut RpgState, seconds: i64) -> i64 {
    if seconds <= 0 {
        return 0;
    }
    let active_bots = state.bots.min(state.servers * SERVER_BOT_CAPACITY);
    let mut income = active_bots * BOT_INCOME_RATE * seconds;
    if state.hunger > 80.0 {
        income /= 2;
    }
    if state.sanity < 20.0 {
        income = ((income as f64) * 1.5) as i64;
    }
    state.balance += income;
    state.total_earned += income;

    let sf = seconds as f64;
    state.hunger = (state.hunger + sf * 0.1).min(100.0);
    if state.hunger > 70.0 {
        state.energy = (state.energy - sf * 0.5).max(0.0);
        state.sanity = (state.sanity - sf * 0.3).max(0.0);
    } else {
        state.energy = (state.energy - sf * 0.1).max(0.0);
    }
    let sanity_decay = 0.05 * (1.0 + state.horror_level as f64) * sf;
    state.sanity = (state.sanity - sanity_decay).max(0.0);

    state.hunger = (state.hunger * 100.0).round() / 100.0;
    state.energy = (state.energy * 100.0).round() / 100.0;
    state.sanity = (state.sanity * 100.0).round() / 100.0;
    income
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpg_economy_lifecycle() {
        let mut st = init_game_state(1500);
        assert_eq!(calculate_bot_price(0), 100);
        assert_eq!(calculate_server_price(1), 1500);
        let earned = process_click(&mut st);
        assert_eq!(earned, 1);
        assert_eq!(st.energy, 98.0);
        let (ok, _) = buy_bot(&mut st);
        assert!(ok);
        let inc = tick_economy(&mut st, 10);
        assert_eq!(inc, 20);
        st.sanity = 10.0;
        let panic_earn = process_click(&mut st);
        assert_eq!(panic_earn, 2);
        let (healed, _) = heal_sanity(&mut st);
        assert!(healed);
    }
}
