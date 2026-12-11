//! HTTP routes for the imposter game, nested under
//! `/api/v1/game/{game_id}/imposter`.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post, put},
};
use serde::Deserialize;
use sqlx::SqliteConnection;

use super::{Change, ImposterSettings, Mode, ModeInfo, Round, RoundView, now_ms, timers};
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
        .route("/rounds/current/mode", post(choose_mode))
        .route("/rounds/current/ready", post(mark_ready))
        .route("/rounds/current/answer", post(submit_answer))
        .route("/rounds/current/selection", put(select_vote))
        .route("/rounds/current/votes", post(submit_vote))
        .route("/rounds/current/reveal", post(reveal))
        .route("/rounds/{round_number}", get(get_round))
        .route("/tv", get(crate::ws::tv_handler))
}

#[derive(Debug, Deserialize)]
pub struct PlayerQuery {
    pub player_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ReadyRequest {
    pub player_id: String,
}

#[derive(Debug, Deserialize)]
pub struct AnswerRequest {
    pub player_id: String,
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct ChooseModeRequest {
    pub player_id: String,
    pub mode: Mode,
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

/// Publish what a transition did, end the game (closing its sockets) if it
/// finished, and arm the timer for the round's new deadline.
pub(crate) fn announce(state: &AppState, round: &Round, view: &RoundView, change: Change) {
    let game_id = &round.game_id;
    let round_number = round.round_number;
    match change {
        Change::RoundStarted => state.hub.publish(
            game_id,
            GameEvent::RoundStarted {
                round_number,
                phase: round.phase,
                set_number: round.set_number,
                round_in_set: round.round_in_set,
                chooser_id: round.chooser_id.clone(),
                choices: view.choices.clone(),
                mode: round.mode,
                deadline: round.deadline,
            },
        ),
        Change::ModeChosen => {
            if let Some(mode) = round.mode {
                state.hub.publish(
                    game_id,
                    GameEvent::ModeChosen {
                        round_number,
                        mode,
                        deadline: round.deadline,
                    },
                );
            }
        }
        Change::CountdownStarted => {
            if let (Some(answer_at), Some(voting_at)) = (round.answer_at, round.deadline) {
                state.hub.publish(
                    game_id,
                    GameEvent::CountdownStarted {
                        round_number,
                        answer_at,
                        voting_at,
                    },
                );
            }
        }
        Change::VotingStarted => state.hub.publish(
            game_id,
            GameEvent::VotingStarted {
                round_number,
                deadline: round.deadline,
                prompt: view.prompt.clone(),
                answers: view.answers.clone(),
            },
        ),
        Change::Revealed { game_finished } => {
            if let Some(result) = &view.result {
                state.hub.publish(
                    game_id,
                    GameEvent::RoundRevealed {
                        result: result.clone(),
                        next_round_at: round.deadline,
                    },
                );
            }
            if game_finished {
                state.hub.publish(game_id, GameEvent::GameEnded);
                state.hub.close(game_id);
            }
        }
    }
    timers::schedule(state, round);
}

async fn start_round(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
) -> AppResult<(StatusCode, Json<RoundView>)> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, settings) = load_game(&mut tx, &game_id).await?;
    ensure_active(&game)?;
    let round = super::start_round(&mut tx, &game, &settings, &state.timing, now_ms()).await?;
    let view = super::round_view(&mut tx, &round, None).await?;
    tx.commit().await?;

    announce(&state, &round, &view, Change::RoundStarted);
    Ok((StatusCode::CREATED, Json(view)))
}

/// `GET /api/v1/imposter/modes`: every mode, and whether it is enabled by
/// default in new games.
pub async fn list_modes(State(state): State<AppState>) -> AppResult<Json<Vec<ModeInfo>>> {
    let mut conn = state.pool.acquire().await?;
    Ok(Json(super::list_modes(&mut conn).await?))
}

async fn choose_mode(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
    Json(body): Json<ChooseModeRequest>,
) -> AppResult<Json<RoundView>> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, settings) = load_game(&mut tx, &game_id).await?;
    ensure_active(&game)?;
    let (round, change) = super::choose_mode(
        &mut tx,
        &game_id,
        &body.player_id,
        body.mode,
        &settings,
        &state.timing,
        now_ms(),
    )
    .await?;
    let view = super::round_view(&mut tx, &round, Some(&body.player_id)).await?;
    tx.commit().await?;

    announce(&state, &round, &view, change);
    Ok(Json(view))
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

async fn mark_ready(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
    Json(body): Json<ReadyRequest>,
) -> AppResult<Json<RoundView>> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, settings) = load_game(&mut tx, &game_id).await?;
    ensure_active(&game)?;
    let (round, change) = super::mark_ready(
        &mut tx,
        &game_id,
        &body.player_id,
        &settings,
        &state.timing,
        now_ms(),
    )
    .await?;
    let view = super::round_view(&mut tx, &round, None).await?;
    tx.commit().await?;

    announce_ready(&state, &round, &view, body.player_id, change);
    Ok(Json(view))
}

/// `POST /rounds/current/answer`: a player's answer in a written round,
/// which also marks them ready.
async fn submit_answer(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
    Json(body): Json<AnswerRequest>,
) -> AppResult<Json<RoundView>> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, settings) = load_game(&mut tx, &game_id).await?;
    ensure_active(&game)?;
    let (round, change) = super::submit_answer(
        &mut tx,
        &game_id,
        &body.player_id,
        &body.text,
        &settings,
        &state.timing,
        now_ms(),
    )
    .await?;
    let view = super::round_view(&mut tx, &round, None).await?;
    tx.commit().await?;

    announce_ready(&state, &round, &view, body.player_id, change);
    Ok(Json(view))
}

/// Publish that a player is ready, then whatever that set off.
fn announce_ready(
    state: &AppState,
    round: &Round,
    view: &RoundView,
    player_id: String,
    change: Option<Change>,
) {
    state.hub.publish(
        &round.game_id,
        GameEvent::PlayerReady {
            round_number: view.round_number,
            player_id,
            ready: view.ready_ids.len() as i64,
            total: view.total_players,
        },
    );
    if let Some(change) = change {
        announce(state, round, view, change);
    }
}

async fn select_vote(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
    Json(body): Json<VoteRequest>,
) -> AppResult<Json<RoundView>> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, _) = load_game(&mut tx, &game_id).await?;
    ensure_active(&game)?;
    let round = super::select_vote(&mut tx, &game_id, &body.voter_id, &body.target_id).await?;
    let view = super::round_view(&mut tx, &round, Some(&body.voter_id)).await?;
    tx.commit().await?;
    Ok(Json(view))
}

async fn submit_vote(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
    Json(body): Json<VoteRequest>,
) -> AppResult<Json<RoundView>> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let (game, settings) = load_game(&mut tx, &game_id).await?;
    ensure_active(&game)?;
    let (round, change) = super::submit_vote(
        &mut tx,
        &game_id,
        &body.voter_id,
        &body.target_id,
        &settings,
        &state.timing,
        now_ms(),
    )
    .await?;
    let view = super::round_view(&mut tx, &round, Some(&body.voter_id)).await?;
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
    if let Some(change) = change {
        announce(&state, &round, &view, change);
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
    let (round, change) =
        super::reveal(&mut tx, &game_id, &settings, &state.timing, now_ms()).await?;
    let view = super::round_view(&mut tx, &round, None).await?;
    tx.commit().await?;

    announce(&state, &round, &view, change);
    Ok(Json(view))
}
