use std::collections::HashSet;

use rand::seq::SliceRandom;

use super::data::{category_pool, CATEGORIES, SPECIAL_CARDS_POOL};
use super::models::{BunkerCard, SpecialCard};

fn unique_sample(pool: &[&str], n: usize) -> Vec<String> {
    let mut values: Vec<String> = Vec::with_capacity(pool.len());
    let mut seen = HashSet::new();
    for &item in pool {
        if seen.insert(item) {
            values.push(item.to_string());
        }
    }
    if values.is_empty() {
        return vec!["данные утеряны".to_string(); n];
    }
    let mut rng = rand::thread_rng();
    values.shuffle(&mut rng);
    let mut out: Vec<String> = values.iter().take(n).cloned().collect();
    while out.len() < n {
        let mut extra = values.clone();
        extra.shuffle(&mut rng);
        let need = n - out.len();
        out.extend(extra.into_iter().take(need));
    }
    out
}

pub fn deal_hands(num_players: usize) -> Vec<Vec<BunkerCard>> {
    let mut hands: Vec<Vec<BunkerCard>> = vec![Vec::new(); num_players];
    for &(cat_id, cat_name, icon) in CATEGORIES {
        let sampled = unique_sample(category_pool(cat_id), num_players);
        for (hand, value) in hands.iter_mut().zip(sampled.into_iter()) {
            hand.push(BunkerCard {
                category_id: cat_id,
                category_name: cat_name,
                value,
                icon,
                revealed: false,
            });
        }
    }
    hands
}

pub fn deal_special_cards(num_players: usize) -> Vec<Option<SpecialCard>> {
    if SPECIAL_CARDS_POOL.is_empty() {
        return vec![None; num_players];
    }
    let mut rng = rand::thread_rng();
    let mut out = Vec::with_capacity(num_players);
    let mut pool: Vec<SpecialCard> = Vec::new();
    for _ in 0..num_players {
        if pool.is_empty() {
            pool = SPECIAL_CARDS_POOL.to_vec();
            pool.shuffle(&mut rng);
        }
        out.push(pool.pop());
    }
    out
}

pub fn random_value_for(cat_id: &str, exclude: &HashSet<String>) -> String {
    let base = category_pool(cat_id);
    let filtered: Vec<&str> = base
        .iter()
        .copied()
        .filter(|v| !exclude.contains(*v))
        .collect();
    let mut rng = rand::thread_rng();
    if let Some(&v) = filtered.choose(&mut rng) {
        return v.to_string();
    }
    base.choose(&mut rng)
        .copied()
        .unwrap_or("данные утеряны")
        .to_string()
}
