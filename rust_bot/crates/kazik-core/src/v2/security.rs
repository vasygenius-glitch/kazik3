use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use dashmap::DashMap;
use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;

use crate::v2::conf::INIT_DATA_MAX_AGE;

type HmacSha256 = Hmac<Sha256>;

const B36: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";

fn derive_key(bot_token: &str, purpose: &str) -> Vec<u8> {
    let mut msg = b"kazik-v2:".to_vec();
    msg.extend_from_slice(purpose.as_bytes());
    let mut mac = HmacSha256::new_from_slice(&msg).expect("HMAC key");
    mac.update(bot_token.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn sig(bot_token: &str, purpose: &str, payload: &str, size: usize) -> String {
    let key = derive_key(bot_token, purpose);
    let mut mac = HmacSha256::new_from_slice(&key).expect("HMAC key");
    mac.update(payload.as_bytes());
    let raw = mac.finalize().into_bytes();
    let encoded = URL_SAFE_NO_PAD.encode(raw);
    encoded
        .chars()
        .take(size)
        .map(|c| match c {
            '-' => 'x',
            '_' => 'y',
            other => other,
        })
        .collect()
}

fn to_b36(mut n: u64) -> String {
    let mut out = Vec::new();
    loop {
        let r = (n % 36) as usize;
        n /= 36;
        out.push(B36[r]);
        if n == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).unwrap()
}

pub fn chat_token(bot_token: &str, chat_id: i64) -> String {
    let prefix = if chat_id < 0 { 'g' } else { 'p' };
    let abs_id = chat_id.unsigned_abs();
    let body = format!("{}{}", prefix, to_b36(abs_id));
    let s = sig(bot_token, "chat", &body, 14);
    format!("{body}{s}")
}

pub fn parse_chat_token(bot_token: &str, raw_token: &str) -> Option<i64> {
    let mut token = raw_token.trim();
    if let Some(stripped) = token.strip_prefix("v2_") {
        token = stripped;
    }
    if !token.is_ascii() || token.len() < 16 || token.len() > 64 {
        return None;
    }
    let first = token.as_bytes()[0] as char;
    if first != 'g' && first != 'p' {
        return None;
    }
    let split_idx = token.len() - 14;
    let (body, s) = token.split_at(split_idx);
    let expected = sig(bot_token, "chat", body, 14);
    if !constant_time_eq(s.as_bytes(), expected.as_bytes()) {
        return None;
    }
    let value = i64::from_str_radix(&body[1..], 36).ok()?;
    Some(if first == 'g' { -value } else { value })
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Clone)]
pub struct VerifiedInitData {
    pub user: Value,
    pub start_param: String,
    pub chat_type: String,
    pub auth_date: i64,
}

pub fn check_webapp_signature(bot_token: &str, init_data: &str) -> Option<HashMap<String, String>> {
    if init_data.is_empty() || init_data.len() > 4096 || bot_token.is_empty() {
        return None;
    }
    let mut pairs: Vec<(String, String)> = url::form_urlencoded::parse(init_data.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    let mut hash_hex: Option<String> = None;
    pairs.retain(|(k, v)| {
        if k == "hash" {
            hash_hex = Some(v.clone());
            false
        } else {
            true
        }
    });
    let hash_hex = hash_hex?;
    pairs.sort_by(|a, b| a.0.cmp(&b.0));

    let data_check_string = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n");

    let mut secret_mac = HmacSha256::new_from_slice(b"WebAppData").expect("HMAC key");
    secret_mac.update(bot_token.as_bytes());
    let secret_key = secret_mac.finalize().into_bytes();

    let mut calc = HmacSha256::new_from_slice(&secret_key).expect("HMAC key");
    calc.update(data_check_string.as_bytes());
    let calc_hex = hex::encode(calc.finalize().into_bytes());

    if !constant_time_eq(calc_hex.as_bytes(), hash_hex.to_lowercase().as_bytes()) {
        return None;
    }

    Some(pairs.into_iter().collect())
}

pub fn verify_init_data(
    bot_token: &str,
    init_data: &str,
    now_override: Option<i64>,
) -> Option<VerifiedInitData> {
    let data = check_webapp_signature(bot_token, init_data)?;
    let user_str = data.get("user")?;
    let user: Value = serde_json::from_str(user_str).ok()?;
    if !user.is_object() || user.get("id").and_then(|v| v.as_i64()).is_none() {
        return None;
    }
    let auth_date: i64 = data.get("auth_date")?.parse().ok()?;
    let now = now_override.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64
    });
    if auth_date <= 0 || now - auth_date > INIT_DATA_MAX_AGE || auth_date - now > 300 {
        return None;
    }
    Some(VerifiedInitData {
        user,
        start_param: data.get("start_param").cloned().unwrap_or_default(),
        chat_type: data.get("chat_type").cloned().unwrap_or_default(),
        auth_date,
    })
}

pub struct HandleStore {
    handles: DashMap<String, i64>,
}

impl HandleStore {
    pub fn new() -> Self {
        Self {
            handles: DashMap::new(),
        }
    }

    pub fn handle_for(&self, bot_token: &str, user_id: i64) -> String {
        let h = format!("h{}", sig(bot_token, "handle", &user_id.to_string(), 12));
        self.handles.insert(h.clone(), user_id);
        h
    }

    pub fn user_for_handle(&self, handle: &str) -> Option<i64> {
        self.handles.get(handle).map(|v| *v)
    }
}

impl Default for HandleStore {
    fn default() -> Self {
        Self::new()
    }
}

pub struct RateLimiter {
    limit: usize,
    window_secs: f64,
    hits: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl RateLimiter {
    pub fn new(limit: usize, window_secs: f64) -> Self {
        Self {
            limit,
            window_secs,
            hits: Mutex::new(HashMap::new()),
        }
    }

    pub fn allow(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut map = self.hits.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(key) && map.len() > 5000 {
            map.clear();
        }
        let q = map.entry(key.to_string()).or_default();
        while let Some(&front) = q.front() {
            if now.duration_since(front).as_secs_f64() > self.window_secs {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= self.limit {
            return false;
        }
        q.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_token_round_trip() {
        let token = "123456:TEST_BOT_TOKEN";
        let ct = chat_token(token, -1001234567890);
        assert_eq!(parse_chat_token(token, &ct), Some(-1001234567890));
        assert_eq!(
            parse_chat_token(token, &format!("v2_{ct}")),
            Some(-1001234567890)
        );
        // Tampered token fails
        let mut tampered = ct.clone();
        tampered.pop();
        tampered.push(if ct.ends_with('a') { 'b' } else { 'a' });
        assert_eq!(parse_chat_token(token, &tampered), None);
    }

    #[test]
    fn init_data_signature_validates() {
        let token = "123456:TEST_BOT_TOKEN";
        let now = 1_700_000_000_i64;
        let user_json = r#"{"id":100001,"first_name":"Alice"}"#;
        let mut pairs = vec![
            ("auth_date", now.to_string()),
            ("start_param", chat_token(token, -100123)),
            ("user", user_json.to_string()),
        ];
        pairs.sort_by(|a, b| a.0.cmp(b.0));
        let dcs = pairs
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n");

        let mut sec = HmacSha256::new_from_slice(b"WebAppData").unwrap();
        sec.update(token.as_bytes());
        let mut calc = HmacSha256::new_from_slice(&sec.finalize().into_bytes()).unwrap();
        calc.update(dcs.as_bytes());
        let hash = hex::encode(calc.finalize().into_bytes());

        let encoded = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("auth_date", &now.to_string())
            .append_pair("start_param", &chat_token(token, -100123))
            .append_pair("user", user_json)
            .append_pair("hash", &hash)
            .finish();

        let verified = verify_init_data(token, &encoded, Some(now + 10)).unwrap();
        assert_eq!(verified.user["id"], 100001);
        assert!(verify_init_data(token, &encoded, Some(now + INIT_DATA_MAX_AGE + 10)).is_none());
    }
}
