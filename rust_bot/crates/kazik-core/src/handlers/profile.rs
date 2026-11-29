use kazik_tg::{BotClient, Message};

use crate::escape::escape_html;
use crate::prestige::get_prestige_perks;
use crate::seasons::{get_glitch_text, get_season_string};
use crate::shop_catalog::find_item;
use crate::state::AppState;

pub async fn cmd_profile(state: &AppState, bot: &BotClient, message: &Message) {
    let Some(sender) = &message.from else { return };
    let chat_id = message.chat.id;

    let (target_id, target_name_raw, target_username) = if let Some(rep) = &message.reply_to_message
    {
        if let Some(u) = &rep.from {
            (u.id, u.full_name(), u.username.clone())
        } else {
            (sender.id, sender.full_name(), sender.username.clone())
        }
    } else {
        (sender.id, sender.full_name(), sender.username.clone())
    };
    let mut target_name = escape_html(&target_name_raw);

    let Ok(data) = state
        .user_mgr
        .get_user_data(
            chat_id,
            target_id,
            Some(&target_name),
            target_username.as_deref(),
        )
        .await
    else {
        return;
    };

    let vip_status = if data.get("is_vip").and_then(|v| v.as_bool()).unwrap_or(false) {
        "💎 VIP"
    } else {
        "Обычный"
    };

    let role_text = match data.get("custom_role").and_then(|v| v.as_str()) {
        Some(r) if !r.is_empty() => format!("\n🎭 Роль: <b>{}</b>", escape_html(r)),
        _ => String::new(),
    };

    let balance = data.get("balance").and_then(|v| v.as_i64()).unwrap_or(0);
    let rep = data.get("reputation").and_then(|v| v.as_i64()).unwrap_or(0);
    let clan = escape_html(
        data.get("clan")
            .and_then(|v| v.as_str())
            .unwrap_or("Нет"),
    );
    let warns = data
        .get("warns")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let escort_count = data
        .get("escort_count")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let escort_text = if escort_count > 0 {
        format!("\n🔞 Выебан(а): {escort_count} раз")
    } else {
        String::new()
    };

    // Debts
    let eff_cid = state.user_mgr.resolve_chat_id(chat_id, target_id);
    let mut debt_display = String::new();
    if let Some(debts) = data.get("debts").and_then(|v| v.as_object()) {
        let mut debt_list = Vec::new();
        for (lender_key, amt_val) in debts {
            let amount = amt_val.as_i64().unwrap_or(0);
            if amount <= 0 {
                continue;
            }
            if let Some(banker_str) = lender_key.strip_prefix("bank_") {
                let bank_name = state
                    .db
                    .get_doc(&format!("chats/{eff_cid}/banks/{banker_str}"))
                    .await
                    .ok()
                    .flatten()
                    .and_then(|b| b.get("name").and_then(|v| v.as_str()).map(ToString::to_string))
                    .unwrap_or_else(|| "Банк".to_string());
                debt_list.push(format!("🏦 <b>{}</b> ({amount} сыр.)", escape_html(&bank_name)));
            } else if let Ok(lid) = lender_key.parse::<i64>() {
                let lname = state
                    .user_mgr
                    .get_user_data(chat_id, lid, None, None)
                    .await
                    .ok()
                    .and_then(|d| d.get("full_name").and_then(|v| v.as_str()).map(ToString::to_string))
                    .unwrap_or_else(|| format!("Юзер {lender_key}"));
                debt_list.push(format!("👤 <b>{}</b> ({amount} сыр.)", escape_html(&lname)));
            }
        }
        if !debt_list.is_empty() {
            debt_display = format!("\n💸 <b>Долги:</b> {}", debt_list.join(", "));
        }
    }

    // Marriage
    let mut partner_text = "Нет".to_string();
    if let Some(pid) = data.get("partner").and_then(|v| v.as_i64()) {
        if let Ok(pdata) = state.user_mgr.get_user_data(chat_id, pid, None, None).await {
            let pname = pdata
                .get("full_name")
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("ID: {pid}"));
            partner_text = escape_html(&pname);
        }
    }

    // Cars & Businesses
    let mut cars = 0_i64;
    let mut biz = 0_i64;
    if let Some(inv) = data.get("inventory").and_then(|v| v.as_object()) {
        for (k, v) in inv {
            let cnt = v.as_i64().unwrap_or(0);
            if let Some(item) = find_item(k) {
                if item.cat == "cars" {
                    cars += cnt;
                } else if item.cat == "biz" {
                    biz += cnt;
                }
            }
        }
    }

    let bank_deposit = data
        .get("bank_deposit")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let balance_label = get_season_string(&state.db, &state.cache, "balance", "💰 Баланс").await;
    let bank_label =
        get_season_string(&state.db, &state.cache, "bank_label", "🏦 В банке").await;
    let mut profile_header =
        get_season_string(&state.db, &state.cache, "profile", "Профиль").await;

    profile_header = get_glitch_text(&state.db, &state.cache, &profile_header).await;
    target_name = get_glitch_text(&state.db, &state.cache, &target_name).await;

    let is_offshore = data
        .get("is_offshore")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let bank_text = if is_offshore && sender.id != target_id {
        format!("{bank_label}: <i>Скрыто (Оффшор)</i>\n\n")
    } else {
        format!("{bank_label}: <b>{bank_deposit}</b> сыр.\n\n")
    };

    let msg_count = state
        .db
        .get_doc(&format!("chats/{eff_cid}/stats/{target_id}"))
        .await
        .ok()
        .flatten()
        .and_then(|d| d.get("all_time").and_then(|v| v.as_i64()))
        .unwrap_or(0);

    let raw_bio = escape_html(
        data.get("bio")
            .and_then(|v| v.as_str())
            .unwrap_or("Нет описания."),
    );
    let bio = get_glitch_text(&state.db, &state.cache, &raw_bio).await;

    let pperks = get_prestige_perks(&data);
    let prestige_str = if pperks.level > 0 {
        let pct = ((pperks.income_multiplier - 1.0) * 100.0) as i64;
        format!(
            "🎖 Престиж: <b>[{}/6] {} {}</b> (+{}% доход)\n",
            pperks.level, pperks.badge, pperks.name, pct
        )
    } else {
        String::new()
    };

    let text = format!(
        "👤 <b>{profile_header}: {target_name}</b>\n\
         <i>{bio}</i>\n\n\
         Статус: {vip_status}{role_text}\n\
         {prestige_str}\
         Репутация: {rep} 📈\n\
         Предупреждения: {warns}/3 ⚠️{escort_text}\n\
         {debt_display}\n\
         {balance_label}: <b>{balance}</b> сыр.\n\
         {bank_text}\
         🛡 Клан: {clan}\n\
         💍 Брак: {partner_text}\n\n\
         🚗 Машин: {cars}\n\
         🏢 Бизнесов: {biz}\n\n\
         💬 Сообщений в чате: {msg_count}"
    );
    let _ = bot.send_html(chat_id, text).await;
}
