//! HTTP routes for the imposter game, nested under
//! `/api/v1/game/{game_id}/imposter`.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use sqlx::SqliteConnection;

use super::{ImposterSettings, Phase, Round, RoundView};
use crate::{
    db::BEGIN_WRITE,
    error::{AppError, AppResult},
    games::{self, Game, GameStatus, GameType},
    hub::GameEvent,
    state::AppState,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/rounds", post(start_round))
        .route("/rounds/current", get(get_current_round))
        .route("/rounds/current/voting", post(start_voting))
        .route("/rounds/current/votes", post(cast_vote))
        .route("/rounds/current/reveal", post(reveal))
        .route("/rounds/{round_number}", get(get_round))
        .route("/tv", get(crate::ws::tv_handler))
}

#[derive(Debug, Deserialize)]
pub struct PlayerQuery {
    pub player_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct VoteRequest {
    pub voter_id: String,
    pub target_id: String,
}

pub(crate) async fn load_game(
    conn: &mut SqliteConnection,
    game_id: &str,
) -> AppResult<(Game, ImposterSettings)> {
    let game = games::fetch_game(conn, game_id).await?;
    if game.game_type != GameType::Imposter {
        return Err(AppError::bad_request(format!(
            "game {game_id} is not an imposter game"
        )));
    }
    let settings = super::fetch_settings(conn, game_id).await?;
    Ok((game, settings))
}

fn ensure_active(game: &Game) -> AppResult<()> {
    if game.status == GameStatus::Finished {
        return Err(AppError::conflict("game has finished"));
    }
    Ok(())
}

/// If `round` has just been revealed and it was the last one, finish the
/// game. Returns whether the game finished. Run inside the write transaction.
async fn finish_if_last_round(
    conn: &mut SqliteConnection,
    settings: &ImposterSettings,
    round: &Round,
) -> AppResult<bool> {
    if round.phase == Phase::Revealed && settings.is_last_round(round) {
        return games::finish(conn, &round.game_id).await;
    }
    Ok(false)
}

/// Publish the events that follow a round reaching the revealed phase, and
/// end the game (closing its sockets) if that was the final round.
fn publish_reveal(state: &AppState, game_id: &str, view: &RoundView, game_finished: bool) {
    if let Some(result) = &view.result {
        state.hub.publish(
            game_id,
            GameEvent::RoundRevealed {
                result: result.clone(),
            },
        );
    }
    if game_finished {
        state.hub.publish(game_id, GameEvent::GameEnded);
        state.hub.close(game_id);
    }
}

async fn start_round(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
) -> AppResult<(StatusCode, Json<RoundView>)> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, settings) = load_game(&mut tx, &game_id).await?;
    ensure_active(&game)?;
    let round = super::start_round(&mut tx, &game, &settings).await?;
    let view = super::round_view(&mut tx, &round, None).await?;
    tx.commit().await?;

    state.hub.publish(
        &game_id,
        GameEvent::RoundStarted {
            round_number: view.round_number,
        },
    );
    Ok((StatusCode::CREATED, Json(view)))
}

async fn get_current_round(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
    Query(query): Query<PlayerQuery>,
) -> AppResult<Json<RoundView>> {
    let mut conn = state.pool.acquire().await?;
    load_game(&mut conn, &game_id).await?;
    let round = super::require_current_round(&mut conn, &game_id).await?;
    Ok(Json(
        super::round_view(&mut conn, &round, query.player_id.as_deref()).await?,
    ))
}

async fn get_round(
    State(state): State<AppState>,
    Path((game_id, round_number)): Path<(String, i64)>,
    Query(query): Query<PlayerQuery>,
) -> AppResult<Json<RoundView>> {
    let mut conn = state.pool.acquire().await?;
    load_game(&mut conn, &game_id).await?;
    let round = super::round_by_number(&mut conn, &game_id, round_number).await?;
    Ok(Json(
        super::round_view(&mut conn, &round, query.player_id.as_deref()).await?,
    ))
}

async fn start_voting(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
) -> AppResult<Json<RoundView>> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, _) = load_game(&mut tx, &game_id).await?;
    ensure_active(&game)?;
    let round = super::start_voting(&mut tx, &game_id).await?;
    let view = super::round_view(&mut tx, &round, None).await?;
    tx.commit().await?;

    state.hub.publish(
        &game_id,
        GameEvent::VotingStarted {
            round_number: view.round_number,
        },
    );
    Ok(Json(view))
}

async fn cast_vote(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
    Json(body): Json<VoteRequest>,
) -> AppResult<Json<RoundView>> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, settings) = load_game(&mut tx, &game_id).await?;
    ensure_active(&game)?;
    let round = super::cast_vote(&mut tx, &game_id, &body.voter_id, &body.target_id).await?;
    let view = super::round_view(&mut tx, &round, None).await?;
    let game_finished = finish_if_last_round(&mut tx, &settings, &round).await?;
    tx.commit().await?;

    state.hub.publish(
        &game_id,
        GameEvent::VoteCast {
            round_number: view.round_number,
            voter_id: body.voter_id,
            votes: view.votes_cast,
            total: view.total_players,
        },
    );
    if view.phase == Phase::Revealed {
        publish_reveal(&state, &game_id, &view, game_finished);
    }
    Ok(Json(view))
}

async fn reveal(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
) -> AppResult<Json<RoundView>> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, settings) = load_game(&mut tx, &game_id).await?;
    ensure_active(&game)?;
    let round = super::reveal(&mut tx, &game_id).await?;
    let view = super::round_view(&mut tx, &round, None).await?;
    let game_finished = finish_if_last_round(&mut tx, &settings, &round).await?;
    tx.commit().await?;

    publish_reveal(&state, &game_id, &view, game_finished);
    Ok(Json(view))
}
