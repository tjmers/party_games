use sqlx::SqlitePool;

use crate::{games::imposter::Timing, hub::Hub};

#[derive(Clone)]
pub struct AppState {
    pub pool: SqlitePool,
    pub hub: Hub,
    pub timing: Timing,
}

impl AppState {
    pub fn new(pool: SqlitePool) -> Self {
        Self::with_timing(pool, Timing::default())
    }

    pub fn with_timing(pool: SqlitePool, timing: Timing) -> Self {
        Self {
            pool,
            hub: Hub::default(),
            timing,
        }
    }
}
