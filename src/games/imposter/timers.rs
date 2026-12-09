//! Fires round deadlines. After every transition the new deadline gets a
//! task that sleeps until then and calls [`super::advance_if_due`]. Tasks
//! don't need cancelling: one that wakes after the round has moved on finds
//! nothing due, and the round's real deadline has its own task.

use std::time::Duration;

use super::{Phase, Round, now_ms, routes};
use crate::{db::BEGIN_WRITE, error::AppResult, games::GameStatus, state::AppState};

/// Wake up at `round`'s deadline, if it has one.
pub fn schedule(state: &AppState, round: &Round) {
    let Some(deadline) = round.deadline else {
        return;
    };
    let state = state.clone();
    let game_id = round.game_id.clone();
    tokio::spawn(async move {
        let wait = u64::try_from(deadline - now_ms()).unwrap_or(0);
        tokio::time::sleep(Duration::from_millis(wait)).await;
        if let Err(e) = fire(&state, &game_id).await {
            tracing::error!(game_id, error = %e, "round timer failed");
        }
    });
}

async fn fire(state: &AppState, game_id: &str) -> AppResult<()> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, settings) = routes::load_game(&mut tx, game_id).await?;
    let advanced =
        super::advance_if_due(&mut tx, &game, &settings, &state.timing, now_ms()).await?;
    let Some((round, change)) = advanced else {
        return Ok(());
    };
    let view = super::round_view(&mut tx, &round, None).await?;
    tx.commit().await?;
    routes::announce(state, &round, &view, change);
    Ok(())
}

/// Re-arm the timers of every game in progress, e.g. after a restart.
/// Deadlines that passed while the server was down fire straight away.
pub async fn resume(state: &AppState) -> AppResult<()> {
    let mut conn = state.pool.acquire().await?;
    let game_ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM games WHERE game_type = 'imposter' AND status = ?")
            .bind(GameStatus::InProgress)
            .fetch_all(&mut *conn)
            .await?;
    for game_id in game_ids {
        if let Some(mut round) = super::current_round(&mut conn, &game_id).await? {
            // Rounds from before timers existed have no deadline: fire now.
            if round.deadline.is_none() && round.phase != Phase::Revealed {
                round.deadline = Some(now_ms());
            }
            schedule(state, &round);
        }
    }
    Ok(())
}
