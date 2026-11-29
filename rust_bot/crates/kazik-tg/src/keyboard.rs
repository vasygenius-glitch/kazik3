use crate::types::{InlineKeyboardButton, InlineKeyboardMarkup, WebAppInfo};

#[derive(Debug, Default, Clone)]
pub struct InlineKeyboardBuilder {
    buttons: Vec<InlineKeyboardButton>,
    rows: Vec<Vec<InlineKeyboardButton>>,
}

impl InlineKeyboardBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn button(mut self, text: impl Into<String>, callback_data: impl Into<String>) -> Self {
        self.buttons.push(InlineKeyboardButton {
            text: text.into(),
            callback_data: Some(callback_data.into()),
            url: None,
            web_app: None,
        });
        self
    }

    pub fn url_button(mut self, text: impl Into<String>, url: impl Into<String>) -> Self {
        self.buttons.push(InlineKeyboardButton {
            text: text.into(),
            callback_data: None,
            url: Some(url.into()),
            web_app: None,
        });
        self
    }

    pub fn web_app_button(mut self, text: impl Into<String>, url: impl Into<String>) -> Self {
        self.buttons.push(InlineKeyboardButton {
            text: text.into(),
            callback_data: None,
            url: None,
            web_app: Some(WebAppInfo { url: url.into() }),
        });
        self
    }

    pub fn row(mut self, row: Vec<InlineKeyboardButton>) -> Self {
        if !self.buttons.is_empty() {
            self.rows.push(std::mem::take(&mut self.buttons));
        }
        if !row.is_empty() {
            self.rows.push(row);
        }
        self
    }

    pub fn adjust(mut self, cols: usize) -> Self {
        let cols = cols.max(1);
        let mut all = Vec::new();
        for row in self.rows.drain(..) {
            all.extend(row);
        }
        all.extend(self.buttons.drain(..));
        self.rows = all.chunks(cols).map(|c| c.to_vec()).collect();
        self
    }

    pub fn adjust_rows(mut self, sizes: &[usize]) -> Self {
        let mut all = Vec::new();
        for row in self.rows.drain(..) {
            all.extend(row);
        }
        all.extend(self.buttons.drain(..));
        let mut idx = 0;
        let mut out = Vec::new();
        for &sz in sizes {
            if idx >= all.len() {
                break;
            }
            let take = sz.max(1).min(all.len() - idx);
            out.push(all[idx..idx + take].to_vec());
            idx += take;
        }
        if idx < all.len() {
            let last_cols = sizes.last().copied().unwrap_or(1).max(1);
            for chunk in all[idx..].chunks(last_cols) {
                out.push(chunk.to_vec());
            }
        }
        self.rows = out;
        self
    }

    pub fn as_markup(mut self) -> InlineKeyboardMarkup {
        if !self.buttons.is_empty() {
            self.rows.push(std::mem::take(&mut self.buttons));
        }
        InlineKeyboardMarkup {
            inline_keyboard: self.rows,
        }
    }
}
