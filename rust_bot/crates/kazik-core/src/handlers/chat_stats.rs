use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use chrono::{Datelike, FixedOffset, Timelike, Utc, Weekday};
use kazik_db::user_manager::now_secs;
use kazik_tg::{BotClient, Message, SendMessageParams};
use serde_json::{json, Map, Value};
use tracing::{error, info};

use crate::diseases::get_active_diseases;
use crate::escape::escape_html;
use crate::handlers::bank::invalidate_bank_cache;
use crate::seasons::get_season_config;
use crate::state::{AppState, ChatStatDelta};
use crate::utils::format_spaces;

fn msk_now() -> chrono::DateTime<FixedOffset> {
    let msk = FixedOffset::east_opt(3 * 3600).unwrap();
    Utc::now().with_timezone(&msk)
}

pub fn record_chat_message(
    state: &AppState,
    chat_id: i64,
    user_id: i64,
    full_name: &str,
    is_bot: bool,
) {
    if is_bot || chat_id >= 0 {
        return;
    }
    let clean_name = escape_html(full_name);
    let mut entry = state
        .chat_stats_batch
        .entry((chat_id, user_id))
        .or_insert_with(|| ChatStatDelta {
            full_name: clean_name.clone(),
            week_inc: 0,
            all_time_inc: 0,
        });
    entry.full_name = clean_name;
    entry.week_inc += 1;
    entry.all_time_inc += 1;
}

pub async fn flush_stats_now(state: &AppState) {
    if state.chat_stats_batch.is_empty() {
        return;
    }
    let keys: Vec<(i64, i64)> = state.chat_stats_batch.iter().map(|e| *e.key()).collect();
    let now_ts = now_secs() as i64;
    for key in keys {
        let Some((_, delta)) = state.chat_stats_batch.remove(&key) else {
            continue;
        };
        let (chat_id, user_id) = key;
        let path = format!("chats/{chat_id}/stats/{user_id}");
        let mut doc = if let Some(cached) = state.chat_stats_cache.get(&key) {
            cached.value().clone()
        } else {
            match state.db.get_doc(&path).await {
                Ok(Some(d)) => d,
                Ok(None) => json!({}),
                Err(e) => {
                    // Re-queue delta so we never overwrite existing stats with zeros on DB error.
                    state
                        .chat_stats_batch
                        .entry(key)
                        .and_modify(|existing| {
                            existing.week_inc += delta.week_inc;
                            existing.all_time_inc += delta.all_time_inc;
                        })
                        .or_insert(delta);
                    error!("Error reading chat stats for {chat_id}:{user_id} (re-queued): {e}");
                    break;
                }
            }
        };
        let prev_week = doc.get("week").and_then(|v| v.as_i64()).unwrap_or(0);
        let prev_all = doc.get("all_time").and_then(|v| v.as_i64()).unwrap_or(0);
        doc["full_name"] = json!(delta.full_name.clone());
        doc["week"] = json!(prev_week + delta.week_inc);
        doc["all_time"] = json!(prev_all + delta.all_time_inc);
        if doc.get("join_date").and_then(|v| v.as_i64()).is_none() {
            doc["join_date"] = json!(now_ts);
        }
        if let Err(e) = state.db.set_doc(&path, doc.clone(), true).await {
            state
                .chat_stats_batch
                .entry(key)
                .and_modify(|existing| {
                    existing.week_inc += delta.week_inc;
                    existing.all_time_inc += delta.all_time_inc;
                })
                .or_insert(delta);
            error!("Error flushing chat stats for {chat_id}:{user_id} (re-queued): {e}");
            break;
        }
        if state.chat_stats_cache.len() > 8000 {
            state.chat_stats_cache.clear();
        }
        state.chat_stats_cache.insert(key, doc);
    }
}

pub async fn flush_stats_task(state: Arc<AppState>) {
    info!("📊 Chat stats flush worker started.");
    loop {
        tokio::time::sleep(Duration::from_secs(900)).await;
        flush_stats_now(&state).await;
    }
}

pub async fn cmd_top(state: &AppState, bot: &BotClient, message: &Message, raw_args: &str) {
    let chat_id = message.chat.id;
    let first = raw_args
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_lowercase();

    let (mode, title_header) = match first.as_str() {
        "all" | "все" | "всё" => ("all", "🏆 <b>Топ самых активных за ВСЁ ВРЕМЯ:</b>"),
        "week" | "неделя" => ("week", "📊 <b>Топ активных за НЕДЕЛЮ:</b>"),
        "old" | "старые" | "олды" => ("old", "👴 <b>Топ самых старых участников (по дате в боте):</b>"),
        "young" | "новые" | "молодые" => ("young", "👶 <b>Топ новичков в чате:</b>"),
        _ => ("all", "🏆 <b>Топ самых активных за ВСЁ ВРЕМЯ:</b>"),
    };

    let stats_cache_key = format!("top_stats_docs_{chat_id}");
    let mut stats_docs: Vec<(String, Value)> = if let Some(cached) = state.cache.get(&stats_cache_key)
    {
        cached
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let uid = item.get("uid")?.as_str()?.to_string();
                        let val = item.get("doc")?.clone();
                        Some((uid, val))
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        let fetched = state
            .db
            .list_collection(&format!("chats/{chat_id}/stats"))
            .await
            .unwrap_or_default();
        if !fetched.is_empty() {
            let arr: Vec<Value> = fetched
                .iter()
                .map(|(uid, doc)| json!({ "uid": uid, "doc": doc }))
                .collect();
            state
                .cache
                .set(stats_cache_key, Value::Array(arr), Some(120.0));
        }
        fetched
    };

    // Overlay un-flushed in-memory deltas for this chat without hitting Firestore.
    for entry in state.chat_stats_batch.iter() {
        let (cid, uid) = *entry.key();
        if cid != chat_id {
            continue;
        }
        let delta = entry.value();
        let uid_s = uid.to_string();
        if let Some((_, doc)) = stats_docs.iter_mut().find(|(id, _)| *id == uid_s) {
            let pw = doc.get("week").and_then(|v| v.as_i64()).unwrap_or(0);
            let pa = doc.get("all_time").and_then(|v| v.as_i64()).unwrap_or(0);
            doc["full_name"] = json!(delta.full_name.clone());
            doc["week"] = json!(pw + delta.week_inc);
            doc["all_time"] = json!(pa + delta.all_time_inc);
        } else {
            stats_docs.push((
                uid_s,
                json!({
                    "full_name": delta.full_name.clone(),
                    "week": delta.week_inc,
                    "all_time": delta.all_time_inc,
                    "join_date": now_secs() as i64,
                }),
            ));
        }
    }

    if stats_docs.is_empty() {
        let _ = bot
            .send_html(chat_id, "Статистика для этого чата пока пуста. Пишите больше сообщений!")
            .await;
        return;
    }

    let hidden_cache_key = format!("top_hidden_users_{chat_id}");
    let hidden_users: HashSet<String> = if let Some(cached) = state.cache.get(&hidden_cache_key) {
        cached
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        let user_docs = state
            .db
            .list_collection(&format!("chats/{chat_id}/users"))
            .await
            .unwrap_or_default();
        let hidden: Vec<String> = user_docs
            .into_iter()
            .filter(|(_, d)| d.get("hide_in_top").and_then(|v| v.as_bool()).unwrap_or(false))
            .map(|(uid, _)| uid)
            .collect();
        let hidden_vals: Vec<Value> = hidden.iter().map(|s| json!(s)).collect();
        state
            .cache
            .set(hidden_cache_key, Value::Array(hidden_vals), Some(300.0));
        hidden.into_iter().collect()
    };

    let mut entries: Vec<(String, Value)> = stats_docs
        .into_iter()
        .filter(|(uid, d)| {
            if hidden_users.contains(uid) {
                return false;
            }
            if matches!(mode, "old" | "young") {
                d.get("join_date").and_then(|v| v.as_i64()).is_some()
            } else {
                true
            }
        })
        .collect();

    match mode {
        "all" => entries.sort_by_key(|(_, d)| -d.get("all_time").and_then(|v| v.as_i64()).unwrap_or(0)),
        "week" => entries.sort_by_key(|(_, d)| -d.get("week").and_then(|v| v.as_i64()).unwrap_or(0)),
        "old" => entries.sort_by_key(|(_, d)| d.get("join_date").and_then(|v| v.as_i64()).unwrap_or(i64::MAX)),
        "young" => entries.sort_by_key(|(_, d)| -d.get("join_date").and_then(|v| v.as_i64()).unwrap_or(0)),
        _ => {}
    }

    if entries.is_empty() {
        let _ = bot.send_html(chat_id, "Нет данных для отображения в этом топе.").await;
        return;
    }

    let now_ts = now_secs() as i64;
    let mut text = format!("{title_header}\n\n");
    for (idx, (_, d)) in entries.into_iter().take(15).enumerate() {
        let name = escape_html(d.get("full_name").and_then(|v| v.as_str()).unwrap_or("Unknown"));
        let medal = match idx {
            0 => "🥇",
            1 => "🥈",
            2 => "🥉",
            _ => "🔸",
        };
        let line = match mode {
            "all" => {
                let c = d.get("all_time").and_then(|v| v.as_i64()).unwrap_or(0);
                format!("{medal} {}. <b>{name}</b> — {c} сообщ.\n", idx + 1)
            }
            "week" => {
                let c = d.get("week").and_then(|v| v.as_i64()).unwrap_or(0);
                format!("{medal} {}. <b>{name}</b> — {c} сообщ.\n", idx + 1)
            }
            _ => {
                let join_ts = d.get("join_date").and_then(|v| v.as_i64()).unwrap_or(now_ts);
                let days = ((now_ts - join_ts) / 86400).max(0);
                format!("{medal} {}. <b>{name}</b> — в чате {days} дн.\n", idx + 1)
            }
        };
        text.push_str(&line);
    }

    text.push_str(
        "\n<i>Другие категории:</i> <code>/top all</code>, <code>/top week</code>, <code>/top old</code>, <code>/top young</code>",
    );
    let _ = bot.send_html(chat_id, text).await;
}

async fn process_scabies_drain(state: &AppState) {
    // Process only active/cached users in memory to avoid scanning all 150+ chats
    // every 10 minutes and exhausting Firestore daily read quota.
    let candidates = state.user_mgr.cached_scabies_candidates().await;
    for (cid, uid) in candidates {
        let Ok(u_data) = state.user_mgr.get_user_data(cid, uid, None, None).await else {
            continue;
        };
        let active = get_active_diseases(
            &state.db,
            &state.cache,
            &state.user_mgr,
            cid,
            uid,
            Some(&u_data),
        )
        .await;
        if active.iter().any(|d| d == "scabies")
            && u_data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0) >= 50
        {
            let _ = state.user_mgr.update_user_balance(cid, uid, -50, None).await;
        }
    }
}

async fn process_daily_bank_cycle(state: &AppState) {
    let season_cfg = get_season_config(&state.db, &state.cache).await;
    let is_summer = season_cfg.get("active").and_then(|v| v.as_bool()).unwrap_or(false)
        && season_cfg.get("id").and_then(|v| v.as_str()) == Some("summer");
    let mult = if is_summer {
        1.0 + state.config.summer_deposit_boost
    } else {
        1.0
    };

    let chats = state.db.list_collection("chats").await.unwrap_or_default();
    for (cid_str, _) in chats {
        let Ok(cid) = cid_str.parse::<i64>() else { continue };
        let users = state
            .db
            .list_collection(&format!("chats/{cid_str}/users"))
            .await
            .unwrap_or_default();
        let banks_list = state
            .db
            .list_collection(&format!("chats/{cid_str}/banks"))
            .await
            .unwrap_or_default();

        let mut banks_map = std::collections::HashMap::new();
        for (bid, bdata) in banks_list {
            banks_map.insert(bid, bdata);
        }

        // Deposit interest
        for (uid_str, u_data) in &users {
            let Ok(uid) = uid_str.parse::<i64>() else { continue };
            let deposit = u_data.get("bank_deposit").and_then(|v| v.as_i64()).unwrap_or(0);
            if deposit <= 0 {
                continue;
            }
            let bank_id = u_data
                .get("bank_name")
                .map(|v| {
                    if let Some(s) = v.as_str() {
                        s.to_string()
                    } else if let Some(n) = v.as_i64() {
                        n.to_string()
                    } else {
                        String::new()
                    }
                })
                .unwrap_or_default();
            if let Some(b_data) = banks_map.get_mut(&bank_id) {
                let rate = b_data.get("deposit_rate").and_then(|v| v.as_f64()).unwrap_or(3.0);
                let banker_cap = b_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);
                let effective_rate = (rate * mult).min(20.0);
                let mut interest = ((deposit as f64) * (effective_rate / 100.0)) as i64;
                if interest > 0 && banker_cap > 0 {
                    if interest > banker_cap {
                        interest = banker_cap;
                    }
                    b_data["capital"] = json!(banker_cap - interest);
                    let mut fields = Map::new();
                    fields.insert("capital".into(), json!(banker_cap - interest));
                    let _ = state
                        .db
                        .update_doc(&format!("chats/{cid_str}/banks/{bank_id}"), fields)
                        .await;
                    let _ = state
                        .user_mgr
                        .update_user_field(cid, uid, "bank_deposit", json!(deposit + interest))
                        .await;
                }
            }
        }

        // Daily banker subsidies + bankruptcy + 5M license tax (reuses already fetched `users`)
        for (uid_str, u_data) in &users {
            if !u_data.get("is_banker").and_then(|v| v.as_bool()).unwrap_or(false) {
                continue;
            }
            let Ok(banker_uid) = uid_str.parse::<i64>() else { continue };
            let Some(b_data) = banks_map.get(uid_str.as_str()) else { continue };
            let b_name = b_data
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Банк")
                .to_string();
            let mut b_cap = b_data.get("capital").and_then(|v| v.as_i64()).unwrap_or(0);

            if b_cap <= 10_000_000 {
                let _ = state
                    .bot
                    .send_html(
                        cid,
                        format!(
                            "🚨 <b>БАНКРОТСТВО БАНКА «{}»!</b>\n\
                             Капитал банка опустился ниже 10.000.000 сыр.!\n\
                             💸 Налоговая списывает все активы, банк прекращает существование!",
                            escape_html(&b_name)
                        ),
                    )
                    .await;
                let _ = state
                    .db
                    .delete_doc(&format!("chats/{cid_str}/banks/{uid_str}"))
                    .await;
                let _ = state
                    .user_mgr
                    .update_user_field(cid, banker_uid, "is_banker", json!(false))
                    .await;
                invalidate_bank_cache(state, cid, Some(banker_uid), Some(&b_name));
                continue;
            }

            let mut fields = Map::new();
            if b_cap < 50_000_000 {
                let mut add = 50_000_000 - b_cap;
                if add > 15_000_000 {
                    add = 15_000_000;
                }
                b_cap += add;
            }
            let new_cap = (b_cap - 5_000_000).max(0);
            fields.insert("capital".into(), json!(new_cap));
            let _ = state
                .db
                .update_doc(&format!("chats/{cid_str}/banks/{uid_str}"), fields)
                .await;
            invalidate_bank_cache(state, cid, Some(banker_uid), Some(&b_name));
        }
    }
}

async fn process_weekly_top_reset(state: &AppState) {
    let chats = state.db.list_collection("chats").await.unwrap_or_default();
    for (cid_str, _) in chats {
        let Ok(cid) = cid_str.parse::<i64>() else { continue };
        let stats = state
            .db
            .list_collection(&format!("chats/{cid_str}/stats"))
            .await
            .unwrap_or_default();
        if stats.is_empty() {
            continue;
        }
        let mut best: Option<(i64, String, i64)> = None;
        for (uid_str, d) in &stats {
            let w = d.get("week").and_then(|v| v.as_i64()).unwrap_or(0);
            if let Ok(uid) = uid_str.parse::<i64>() {
                if best.as_ref().is_none_or(|b| w > b.2) {
                    let fname = d
                        .get("full_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Winner")
                        .to_string();
                    best = Some((uid, fname, w));
                }
            }
        }
        if let Some((top_uid, top_name, max_msgs)) = best {
            if max_msgs > 0 {
                let _ = state
                    .user_mgr
                    .update_user_balance(cid, top_uid, 1500, None)
                    .await;
                let _ = state
                    .bot
                    .send_message(SendMessageParams::new(
                        cid,
                        format!(
                            "🎉 <b>Недельный розыгрыш завершён!</b> 🎉\n\n\
                             Победителем недели становится <b>{}</b> с результатом <b>{max_msgs}</b> сообщений!\n\
                             Ему/ей начисляется приз <b>{} сыроежек</b>! 🍄💰\n\n\
                             <i>Счётчик сообщений за неделю сброшен. Всем удачи на новой неделе!</i>",
                            escape_html(&top_name),
                            format_spaces(1500),
                        ),
                    ))
                    .await;
            }
        }
        for (uid_str, _) in stats {
            if let Ok(uid) = uid_str.parse::<i64>() {
                if let Some(mut cached) = state.chat_stats_cache.get_mut(&(cid, uid)) {
                    cached["week"] = json!(0);
                }
            }
            let mut fields = Map::new();
            fields.insert("week".into(), json!(0));
            let _ = state
                .db
                .update_doc(&format!("chats/{cid_str}/stats/{uid_str}"), fields)
                .await;
        }
    }
}

pub async fn weekly_reset_task(state: Arc<AppState>) {
    info!("📆 Weekly & daily bank/stats reset worker started.");
    let mut last_reset_date = String::new();
    let mut last_daily_bank_date = String::new();

    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let now = msk_now();
        let today_str = now.format("%Y-%m-%d").to_string();

        if now.minute() % 10 == 0 {
            process_scabies_drain(&state).await;
        }

        if now.hour() == 0 && now.minute() == 0 && last_daily_bank_date != today_str {
            last_daily_bank_date = today_str.clone();
            process_daily_bank_cycle(&state).await;
        }

        if now.weekday() == Weekday::Sun
            && now.hour() == 23
            && now.minute() == 59
            && last_reset_date != today_str
        {
            last_reset_date = today_str;
            process_weekly_top_reset(&state).await;
        }
    }
}
