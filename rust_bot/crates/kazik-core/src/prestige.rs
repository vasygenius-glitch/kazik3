use serde_json::Value;

use crate::shop_catalog::{find_item, ItemAction};

#[derive(Debug, Clone)]
pub struct PrestigeTier {
    pub level: i64,
    pub name: &'static str,
    pub roman: &'static str,
    pub badge: &'static str,
    pub cost: i64,
    pub income_multiplier: f64,
    pub tax_discount: i64,
    pub luck_bonus: i64,
    pub starting_bonus: i64,
    pub desc: &'static str,
}

pub const PRESTIGE_TIERS: &[PrestigeTier] = &[
    PrestigeTier {
        level: 1,
        name: "Барон",
        roman: "I",
        badge: "🌟",
        cost: 50_000_000,
        income_multiplier: 1.15,
        tax_discount: 5,
        luck_bonus: 5,
        starting_bonus: 10_000,
        desc: "+15% к доходу, -5% к налогам, доступ к Магазину Престижа I.",
    },
    PrestigeTier {
        level: 2,
        name: "Магнат",
        roman: "II",
        badge: "🌟🌟",
        cost: 250_000_000,
        income_multiplier: 1.30,
        tax_discount: 10,
        luck_bonus: 10,
        starting_bonus: 50_000,
        desc: "+30% к доходу, -10% к налогам, +10% удача, доступ к Магазину Престижа II.",
    },
    PrestigeTier {
        level: 3,
        name: "Олигарх",
        roman: "III",
        badge: "🌟🌟🌟",
        cost: 1_000_000_000,
        income_multiplier: 1.50,
        tax_discount: 15,
        luck_bonus: 15,
        starting_bonus: 250_000,
        desc: "+50% к доходу, -15% к налогам, доступ к Магазину Престижа III.",
    },
    PrestigeTier {
        level: 4,
        name: "Владыка",
        roman: "IV",
        badge: "🌟🌟🌟🌟",
        cost: 5_000_000_000,
        income_multiplier: 1.75,
        tax_discount: 20,
        luck_bonus: 20,
        starting_bonus: 1_000_000,
        desc: "+75% к доходу, -20% к налогам, доступ к Магазину Престижа IV.",
    },
    PrestigeTier {
        level: 5,
        name: "Титан",
        roman: "V",
        badge: "🌟🌟🌟🌟🌟",
        cost: 25_000_000_000,
        income_multiplier: 2.00,
        tax_discount: 25,
        luck_bonus: 25,
        starting_bonus: 5_000_000,
        desc: "+100% (x2) к доходу, -25% к налогам, доступ к Магазину Престижа V.",
    },
    PrestigeTier {
        level: 6,
        name: "Абсолют",
        roman: "VI",
        badge: "👑 АБСОЛЮТ",
        cost: 100_000_000_000,
        income_multiplier: 2.50,
        tax_discount: 35,
        luck_bonus: 35,
        starting_bonus: 25_000_000,
        desc: "+150% (x2.5) к доходу, -35% к налогам, статус Абсолюта, Магазин Престижа VI.",
    },
];

#[derive(Debug, Clone)]
pub struct PrestigePerks {
    pub level: i64,
    pub name: &'static str,
    pub badge: &'static str,
    pub income_multiplier: f64,
    pub tax_discount: i64,
    pub luck_bonus: i64,
}

pub fn get_tier(level: i64) -> Option<&'static PrestigeTier> {
    PRESTIGE_TIERS.iter().find(|t| t.level == level)
}

pub fn get_user_prestige(user_data: &Value) -> i64 {
    user_data
        .get("prestige_level")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
}

pub fn get_prestige_perks(user_data: &Value) -> PrestigePerks {
    let level = get_user_prestige(user_data);
    if level <= 0 {
        return PrestigePerks {
            level: 0,
            name: "Обыватель",
            badge: "▫️",
            income_multiplier: 1.0,
            tax_discount: 0,
            luck_bonus: 0,
        };
    }
    let tier = get_tier(level).unwrap_or(&PRESTIGE_TIERS[PRESTIGE_TIERS.len() - 1]);
    PrestigePerks {
        level,
        name: tier.name,
        badge: tier.badge,
        income_multiplier: tier.income_multiplier,
        tax_discount: tier.tax_discount,
        luck_bonus: tier.luck_bonus,
    }
}

pub fn get_required_business_count(target_tier: i64) -> i64 {
    match target_tier {
        1 => 3,
        2 => 5,
        3 => 7,
        4 => 9,
        5 => 12,
        6 => 15,
        _ => 3,
    }
}

pub fn count_user_businesses(user_data: &Value) -> i64 {
    let Some(inv) = user_data.get("inventory").and_then(|v| v.as_object()) else {
        return 0;
    };
    let mut cnt = 0_i64;
    for (item_id, count_val) in inv {
        let c = count_val.as_i64().unwrap_or(0);
        if c <= 0 {
            continue;
        }
        if let Some(item) = find_item(item_id) {
            if matches!(item.action, ItemAction::Business | ItemAction::Car) {
                cnt += c;
            }
        }
    }
    cnt
}

pub fn calculate_user_net_worth(user_data: &Value) -> i64 {
    let balance = user_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let bank_dep = user_data
        .get("bank_deposit")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let mut total_inv = 0_i64;
    let biz_levels = user_data.get("biz_levels").and_then(|v| v.as_object());

    if let Some(inv) = user_data.get("inventory").and_then(|v| v.as_object()) {
        for (item_id, count_val) in inv {
            let cnt = count_val.as_i64().unwrap_or(0);
            if cnt <= 0 {
                continue;
            }
            if let Some(item) = find_item(item_id) {
                total_inv += item.price * cnt;
                if matches!(item.action, ItemAction::Business) {
                    let lvl = biz_levels
                        .and_then(|m| m.get(item_id))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1);
                    for l in 1..lvl {
                        total_inv += (item.price as f64 * 0.5 * (l as f64)) as i64;
                    }
                }
            }
        }
    }

    (balance + bank_dep + total_inv).max(0)
}

pub fn render_progress_bar(current: i64, target: i64, length: usize) -> String {
    if target <= 0 {
        return "▰".repeat(length);
    }
    let ratio = ((current as f64) / (target as f64)).clamp(0.0, 1.0);
    let filled = (ratio * (length as f64)) as usize;
    let empty = length.saturating_sub(filled);
    format!(
        "{}{} ({}%)",
        "▰".repeat(filled),
        "▱".repeat(empty),
        (ratio * 100.0) as i64
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn net_worth_and_biz_count_work() {
        let data = json!({
            "balance": 10_000_000,
            "bank_deposit": 5_000_000,
            "inventory": { "семечки": 2, "самокат": 1 },
            "biz_levels": { "семечки": 2 }
        });
        assert_eq!(count_user_businesses(&data), 3);
        // 10M + 5M + 2*500 + 500*0.5*1 + 1500 = 15_002_750
        assert_eq!(calculate_user_net_worth(&data), 15_002_750);
        assert_eq!(render_progress_bar(50, 100, 10), "▰▰▰▰▰▱▱▱▱▱ (50%)");
    }
}
