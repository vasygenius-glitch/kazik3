pub mod client;
pub mod keyboard;
pub mod types;

pub use client::{
    BotClient, EditMessageCaptionParams, EditMessageReplyMarkupParams, EditMessageTextParams,
    SendMessageParams, TgError,
};
pub use keyboard::InlineKeyboardBuilder;
pub use types::{
    ApiResponse, BotCommand, CallbackQuery, Chat, ChatMember, ChatPermissions, Dice,
    InlineKeyboardButton, InlineKeyboardMarkup, MenuButton, Message, ResponseParameters, Update,
    User, WebAppInfo,
};

/// Parses a Telegram slash command from message text, e.g.:
/// `/start`, `/v2@kazik_bot on`, `/pay 100`.
/// Returns `(command_lowercase_without_slash_or_mention, trimmed_args)`.
pub fn parse_command(text: &str) -> Option<(String, &str)> {
    let trimmed = text.trim_start();
    if !trimmed.starts_with('/') {
        return None;
    }
    let after_slash = &trimmed[1..];
    if after_slash.is_empty() {
        return None;
    }
    let mut split = after_slash.splitn(2, char::is_whitespace);
    let head = split.next()?;
    let args = split.next().map(str::trim).unwrap_or("");
    let cmd_raw = head.split('@').next().unwrap_or("");
    if cmd_raw.is_empty() {
        return None;
    }
    Some((cmd_raw.to_lowercase(), args))
}

#[cfg(test)]
mod tests {
    use super::parse_command;

    #[test]
    fn parses_commands_and_mentions() {
        assert_eq!(
            parse_command("/start"),
            Some(("start".to_string(), ""))
        );
        assert_eq!(
            parse_command("/v2@MyBot on"),
            Some(("v2".to_string(), "on"))
        );
        assert_eq!(
            parse_command("  /Pay 500  "),
            Some(("pay".to_string(), "500"))
        );
        assert_eq!(parse_command("/зппп"), Some(("зппп".to_string(), "")));
        assert_eq!(parse_command("привет"), None);
    }
}
