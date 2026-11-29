use std::sync::Arc;
use std::time::{Duration, Instant};

use kazik_db::{Database, GlobalCache};
use serde_json::json;
use tokio::sync::Mutex;

const TAX_CACHE_TTL: Duration = Duration::from_secs(300);

pub struct TaxCache {
    cached: Mutex<Option<(i64, Instant)>>,
}

impl TaxCache {
    pub fn new() -> Self {
        Self {
            cached: Mutex::new(None),
        }
    }

    pub async fn get_global_tax(&self, db: &Arc<dyn Database>) -> i64 {
        {
            let guard = self.cached.lock().await;
            if let Some((val, ts)) = *guard {
                if ts.elapsed() < TAX_CACHE_TTL {
                    return val;
                }
            }
        }
        let val = match db.get_doc("bot_settings/economy").await {
            Ok(Some(doc)) => doc.get("tax").and_then(|v| v.as_i64()).unwrap_or(10),
            _ => 10,
        };
        *self.cached.lock().await = Some((val, Instant::now()));
        val
    }

    pub async fn set_global_tax(&self, db: Arc<dyn Database>, tax: i64) {
        *self.cached.lock().await = Some((tax, Instant::now()));
        tokio::spawn(async move {
            let _ = db
                .set_doc("bot_settings/economy", json!({ "tax": tax }), true)
                .await;
        });
    }
}

impl Default for TaxCache {
    fn default() -> Self {
        Self::new()
    }
}

pub fn calculate_progressive_tax(
    cache: &GlobalCache,
    balance: i64,
    base_tax: i64,
    negotiation_skill: i64,
    pet_id: Option<&str>,
) -> i64 {
    let mut tax_multiplier = 1.0_f64;
    if let Some(cfg) = cache.get("current_season") {
        let active = cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
        let id = cfg.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if active && id == "backrooms" {
            tax_multiplier = 1.5;
        }
    }

    let wealth_surcharge = (balance.max(0) / 250_000) * 5;
    let calculated_tax = base_tax + wealth_surcharge;

    let max_reduction = calculated_tax / 2;
    let reduction = negotiation_skill.max(0).min(max_reduction);
    let mut total_tax = calculated_tax - reduction;

    if pet_id == Some("dog") {
        total_tax -= 5;
    }

    let scaled = (total_tax as f64 * tax_multiplier) as i64;
    scaled.clamp(1, 20)
}

pub fn calculate_biz_markup(balance: i64) -> i64 {
    if balance > 100_000_000 {
        20
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progressive_tax_matches_python() {
        let cache = GlobalCache::new(60.0, 64);
        assert_eq!(calculate_progressive_tax(&cache, 1_000, 10, 0, None), 10);
        assert_eq!(calculate_progressive_tax(&cache, 500_000, 10, 0, None), 20);
        assert_eq!(
            calculate_progressive_tax(&cache, 250_000, 10, 10, Some("dog")),
            3
        ); // (15 - 7) - 5 = 3

        cache.set(
            "current_season",
            json!({"active": true, "id": "backrooms"}),
            Some(60.0),
        );
        assert_eq!(calculate_progressive_tax(&cache, 0, 10, 0, None), 15);
    }
}
