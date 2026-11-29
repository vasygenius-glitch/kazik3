use std::time::Duration;

use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use sha2::{Digest, Sha256};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tracing::warn;

const TRUSTED_CLIENT_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
const CHROMIUM_FULL_VERSION: &str = "130.0.2849.68";
const WIN_EPOCH_OFFSET_SECS: f64 = 11_644_473_600.0;

pub fn strip_html_for_tts(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .trim()
        .chars()
        .take(500)
        .collect()
}

pub fn compute_sec_ms_gec(unix_secs: f64) -> String {
    let mut ticks = unix_secs + WIN_EPOCH_OFFSET_SECS;
    ticks -= ticks % 300.0;
    let ticks_100ns = (ticks * 10_000_000.0).round() as u128;
    let payload = format!("{ticks_100ns}{TRUSTED_CLIENT_TOKEN}");
    let digest = Sha256::digest(payload.as_bytes());
    hex::encode_upper(digest)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn build_edge_ssml(text: &str, voice_name: &str) -> String {
    format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'>\
         <voice name='{}'><prosody pitch='+0Hz' rate='+0%' volume='+0%'>{}</prosody></voice></speak>",
        xml_escape(voice_name),
        xml_escape(text)
    )
}

async fn edge_tts_ws(clean_text: &str, voice_name: &str) -> Option<Bytes> {
    let unix_secs = kazik_db::user_manager::now_secs();
    let sec_ms_gec = compute_sec_ms_gec(unix_secs);
    let conn_id = uuid::Uuid::new_v4().simple().to_string();
    let url = format!(
        "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1\
         ?TrustedClientToken={TRUSTED_CLIENT_TOKEN}\
         &Sec-MS-GEC={sec_ms_gec}\
         &Sec-MS-GEC-Version=1-{CHROMIUM_FULL_VERSION}\
         &ConnectionId={conn_id}"
    );

    let mut req = url.into_client_request().ok()?;
    let hdrs = req.headers_mut();
    hdrs.insert("Origin", "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfoldl".parse().ok()?);
    hdrs.insert("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0".parse().ok()?);

    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(6), tokio_tungstenite::connect_async(req))
        .await
        .ok()?
        .ok()?;

    let ts = chrono::Utc::now().format("%a %b %d %Y %H:%M:%S GMT+0000 (Coordinated Universal Time)").to_string();
    let cfg_msg = format!(
        "X-Timestamp:{ts}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n\
         {{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"false\",\"wordBoundaryEnabled\":\"false\"}},\"outputFormat\":\"audio-24khz-48kbitrate-mono-mp3\"}}}}}}}}"
    );
    ws.send(WsMessage::Text(cfg_msg.into())).await.ok()?;

    let req_id = uuid::Uuid::new_v4().simple().to_string();
    let ssml = build_edge_ssml(clean_text, voice_name);
    let ssml_msg = format!(
        "X-RequestId:{req_id}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{ts}Z\r\nPath:ssml\r\n\r\n{ssml}"
    );
    ws.send(WsMessage::Text(ssml_msg.into())).await.ok()?;

    let mut audio_out: Vec<u8> = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    while tokio::time::Instant::now() < deadline {
        let next = tokio::time::timeout(Duration::from_secs(3), ws.next()).await.ok()?;
        match next {
            Some(Ok(WsMessage::Binary(bin))) => {
                if bin.len() >= 2 {
                    let hdr_len = u16::from_be_bytes([bin[0], bin[1]]) as usize;
                    let start = 2 + hdr_len;
                    if start <= bin.len() {
                        let hdr = String::from_utf8_lossy(&bin[2..start]);
                        if hdr.contains("Path:audio") {
                            audio_out.extend_from_slice(&bin[start..]);
                        }
                    }
                }
            }
            Some(Ok(WsMessage::Text(txt))) => {
                if txt.contains("Path:turn.end") {
                    break;
                }
            }
            Some(Ok(WsMessage::Close(_))) | None | Some(Err(_)) => break,
            _ => {}
        }
    }

    if audio_out.is_empty() {
        None
    } else {
        Some(Bytes::from(audio_out))
    }
}

async fn google_tts_fallback(clean_text: &str, lang: &str) -> Option<Bytes> {
    let encoded: String = url::form_urlencoded::byte_serialize(clean_text.as_bytes()).collect();
    let target_url = format!(
        "https://translate.google.com/translate_tts?ie=UTF-8&q={encoded}&tl={lang}&client=tw-ob"
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .build()
        .ok()?;
    let resp = client
        .get(&target_url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() {
        None
    } else {
        Some(bytes)
    }
}

pub async fn text_to_speech_voice(text: &str, voice_name: &str, lang: &str) -> Option<Bytes> {
    if std::env::var("KAZIK_TTS_OFFLINE").as_deref() == Ok("1") {
        return None;
    }
    let clean_text = strip_html_for_tts(text);
    if clean_text.is_empty() {
        return None;
    }

    if let Some(bytes) = edge_tts_ws(&clean_text, voice_name).await {
        return Some(bytes);
    }

    match google_tts_fallback(&clean_text, lang).await {
        Some(bytes) => Some(bytes),
        None => {
            warn!("TTS generation failed for both Edge TTS and Google TTS fallback");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tts_helpers_work() {
        assert_eq!(strip_html_for_tts("  <b>Привет</b> &amp; тест  "), "Привет & тест");
        let gec = compute_sec_ms_gec(1_700_000_000.0);
        assert_eq!(gec.len(), 64);
        assert!(gec.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
        let ssml = build_edge_ssml("Привет <мир>", "ru-RU-DmitryNeural");
        assert!(ssml.contains("Привет &lt;мир&gt;"));
        assert!(ssml.contains("ru-RU-DmitryNeural"));
    }

    #[tokio::test]
    async fn tts_offline_returns_none() {
        std::env::set_var("KAZIK_TTS_OFFLINE", "1");
        assert!(text_to_speech_voice("Тест", "ru-RU-DmitryNeural", "ru").await.is_none());
    }
}
