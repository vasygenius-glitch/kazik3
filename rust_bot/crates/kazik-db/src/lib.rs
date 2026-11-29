pub mod backend;
pub mod cache;
pub mod firestore;
pub mod local;
pub mod user_manager;

pub use backend::{init_db, Database};
pub use cache::GlobalCache;
pub use firestore::FirestoreRestDb;
pub use local::LocalJsonDb;
pub use user_manager::{
    UserManager, BASE_BONUS, BIZ_COUNT_CAP, BIZ_LEVEL_BONUS, BONUS_COOLDOWN, CACHE_TTL,
    DAILY_COOLDOWN, DEFAULT_START_BALANCE, FLUSH_BATCH_SIZE, FLUSH_INTERVAL, LARGE_TX_THRESHOLD,
    MAX_CACHE_SIZE,
};
