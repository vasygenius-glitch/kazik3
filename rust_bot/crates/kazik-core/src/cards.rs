use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

pub const SUITS: &[&str] = &["♠", "♥", "♦", "♣"];
pub const RANKS: &[&str] = &[
    "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "A",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub rank: String,
    pub suit: String,
}

impl Card {
    pub fn new(rank: impl Into<String>, suit: impl Into<String>) -> Self {
        Self {
            rank: rank.into(),
            suit: suit.into(),
        }
    }

    pub fn display(&self) -> String {
        format!("{}{}", self.rank, self.suit)
    }
}

pub fn get_random_card() -> Card {
    let mut rng = rand::thread_rng();
    Card {
        rank: (*RANKS.choose(&mut rng).unwrap()).to_string(),
        suit: (*SUITS.choose(&mut rng).unwrap()).to_string(),
    }
}

pub fn card_value(rank: &str) -> i64 {
    match rank {
        "2" => 2,
        "3" => 3,
        "4" => 4,
        "5" => 5,
        "6" => 6,
        "7" => 7,
        "8" => 8,
        "9" => 9,
        "10" | "J" | "Q" | "K" => 10,
        "A" => 11,
        _ => 0,
    }
}

pub fn calculate_score(cards: &[Card]) -> i64 {
    let mut score = 0;
    let mut aces = 0;
    for card in cards {
        score += card_value(&card.rank);
        if card.rank == "A" {
            aces += 1;
        }
    }
    while score > 21 && aces > 0 {
        score -= 10;
        aces -= 1;
    }
    score
}

pub fn format_cards(cards: &[Card]) -> String {
    cards
        .iter()
        .map(Card::display)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn get_baccarat_score(cards: &[Card]) -> i64 {
    let mut score = 0;
    for card in cards {
        let val = match card.rank.as_str() {
            "A" => 1,
            "10" | "J" | "Q" | "K" => 0,
            other => other.parse::<i64>().unwrap_or(0),
        };
        score += val;
    }
    score % 10
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blackjack_ace_reduction() {
        let hand1 = vec![Card::new("A", "♠"), Card::new("A", "♥"), Card::new("9", "♦")];
        assert_eq!(calculate_score(&hand1), 21);

        let hand2 = vec![Card::new("A", "♠"), Card::new("K", "♥"), Card::new("5", "♣")];
        assert_eq!(calculate_score(&hand2), 16);

        let hand3 = vec![Card::new("A", "♠"), Card::new("K", "♠")];
        assert_eq!(calculate_score(&hand3), 21);
    }

    #[test]
    fn baccarat_scoring_modulo_10() {
        let hand1 = vec![Card::new("9", "♠"), Card::new("8", "♥")];
        assert_eq!(get_baccarat_score(&hand1), 7);

        let hand2 = vec![Card::new("A", "♠"), Card::new("K", "♥"), Card::new("8", "♦")];
        assert_eq!(get_baccarat_score(&hand2), 9);

        let hand3 = vec![Card::new("10", "♠"), Card::new("J", "♥")];
        assert_eq!(get_baccarat_score(&hand3), 0);
    }
}
