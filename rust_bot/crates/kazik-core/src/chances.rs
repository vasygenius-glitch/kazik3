use std::sync::Arc;
use std::time::Instant;

use kazik_db::{Database, GlobalCache, UserManager};
use serde_json::{json, Map, Value};
use tokio::sync::Mutex;

use crate::config::Config;
use crate::diseases::get_active_diseases;
use crate::prestige::get_prestige_perks;
use crate::seasons::get_season_config;

const CHANCES_CACHE_TTL_SECS: f64 = 300.0;

pub struct ChancesManager {
    cache: Mutex<(Map<String, Value>, Option<Instant>)>,
}

impl ChancesManager {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new((Map::new(), None)),
        }
    }

    pub async fn get_game_chance(
        &self,
        cfg: &Config,
        db: &Arc<dyn Database>,
        global_cache: &GlobalCache,
        game_name: &str,
    ) -> i64 {
        let mut chance = {
            let mut guard = self.cache.lock().await;
            let expired = guard
                .1
                .map(|t| t.elapsed().as_secs_f64() >= CHANCES_CACHE_TTL_SECS)
                .unwrap_or(true);
            if expired {
                if let Ok(Some(doc)) = db.get_doc("bot_settings/chances").await {
                    if let Some(map) = doc.as_object() {
                        guard.0 = map.clone();
                    }
                }
                guard.1 = Some(Instant::now());
            }
            guard.0.get(game_name).and_then(|v| v.as_i64()).unwrap_or(-1)
        };

        let season_cfg = get_season_config(db, global_cache).await;
        if season_cfg
            .get("active")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let mut boost = season_cfg
                .get("game_win_chance_boost")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let sid = season_cfg.get("id").and_then(|v| v.as_str()).unwrap_or("");
            if boost == 0 && sid == "warhammer" {
                boost = 15;
            } else if boost == 0 && sid == "summer" && cfg.summer_courage_enabled {
                boost = cfg.summer_win_chance_boost;
            }
            if boost > 0 {
                let base_chance = if chance == -1 { 35 } else { chance };
                chance = (base_chance + boost).min(100);
                return chance;
            }
        }

        chance
    }

    pub async fn set_game_chance(&self, db: Arc<dyn Database>, game_name: &str, pct: i64) {
        {
            let mut guard = self.cache.lock().await;
            guard.0.insert(game_name.to_string(), json!(pct));
        }
        let mut fields = Map::new();
        fields.insert(game_name.to_string(), json!(pct));
        tokio::spawn(async move {
            let _ = db.set_doc("bot_settings/chances", Value::Object(fields), true).await;
        });
    }

    pub async fn get_user_win_chance(
        &self,
        cfg: &Config,
        db: &Arc<dyn Database>,
        global_cache: &GlobalCache,
        user_mgr: &UserManager,
        chat_id: i64,
        user_id: i64,
        game_name: &str,
        base_chance: i64,
    ) -> i64 {
        let chance = self.get_game_chance(cfg, db, global_cache, game_name).await;
        let mut target_chance = if chance == -1 { base_chance } else { chance };

        let Ok(data) = user_mgr.get_user_data(chat_id, user_id, None, None).await else {
            return target_chance;
        };

        let luck_bonus = get_prestige_perks(&data).luck_bonus;
        let pet_id = data
            .get("pet")
            .and_then(|p| p.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("");

        let mut has_unicorn = false;
        if pet_id == "unicorn" {
            let sick = get_active_diseases(db, global_cache, user_mgr, chat_id, user_id, Some(&data)).await;
            if !sick.iter().any(|s| s == "hpv") {
                has_unicorn = true;
            }
        }

        if target_chance == -1 {
            if has_unicorn || luck_bonus > 0 {
                let base_rate = if has_unicorn { 55 } else { 45 };
                return (base_rate + luck_bonus).min(100);
            }
            return -1;
        }

        if has_unicorn {
            target_chance += 10;
        }
        if luck_bonus > 0 {
            target_chance += luck_bonus;
        }
        target_chance.clamp(0, 100)
    }
}

impl Default for ChancesManager {
    fn default() -> Self {
        Self::new()
    }
}
