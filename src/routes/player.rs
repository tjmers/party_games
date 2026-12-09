use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;

use crate::{
    db::BEGIN_WRITE,
    error::{AppError, AppResult},
    games::{self, GameStatus, GameType, Player, imposter},
    hub::GameEvent,
    state::AppState,
};

pub const MAX_NAME_LEN: usize = 32;

#[derive(Debug, Deserialize)]
pub struct CreatePlayerRequest {
    pub game_id: String,
    pub name: String,
}

/// `POST /api/v1/player`: join a game. Each player belongs to exactly one game.
pub async fn create_player(
    State(state): State<AppState>,
    Json(request): Json<CreatePlayerRequest>,
) -> AppResult<(StatusCode, Json<Player>)> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("name must not be empty"));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(AppError::bad_request(format!(
            "name must be at most {MAX_NAME_LEN} characters"
        )));
    }

    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let game = games::fetch_game(&mut tx, &request.game_id).await?;
    if game.status != GameStatus::Lobby {
        return Err(AppError::conflict(
            "players can only join while the game is in the lobby",
        ));
    }

    let max_players = game.game_type.max_players();
    let player_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM players WHERE game_id = ?")
        .bind(&game.id)
        .fetch_one(&mut *tx)
        .await?;
    if player_count >= max_players {
        return Err(AppError::conflict(format!(
            "This game is full ({max_players} players maximum)."
        )));
    }

    let player_id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO players (id, game_id, name) VALUES (?, ?, ?)")
        .bind(&player_id)
        .bind(&game.id)
        .bind(name)
        .execute(&mut *tx)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(db) if db.is_unique_violation() => {
                AppError::conflict(format!("the name '{name}' is already taken in this game"))
            }
            _ => AppError::from(e),
        })?;
    let player = games::fetch_player(&mut tx, &player_id).await?;
    tx.commit().await?;

    state.hub.publish(
        &game.id,
        GameEvent::PlayerJoined {
            player: player.clone(),
        },
    );
    Ok((StatusCode::CREATED, Json(player)))
}

/// `GET /api/v1/game/{game_id}/players`
pub async fn list_players(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
) -> AppResult<Json<Vec<Player>>> {
    let mut conn = state.pool.acquire().await?;
    games::fetch_game(&mut conn, &game_id).await?;
    Ok(Json(games::list_players(&mut conn, &game_id).await?))
}

/// `DELETE /api/v1/game/{game_id}/players/{name}`: kick a player by name.
/// Not used by the frontend; it's for removing someone by hand with curl.
pub async fn remove_player(
    State(state): State<AppState>,
    Path((game_id, name)): Path<(String, String)>,
) -> AppResult<Json<Player>> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let game = games::fetch_game(&mut tx, &game_id).await?;
    if game.status == GameStatus::Finished {
        return Err(AppError::conflict("game has finished"));
    }
    let player = games::fetch_player_by_name(&mut tx, &game_id, name.trim()).await?;

    let removed = match game.game_type {
        GameType::Imposter => {
            let settings = imposter::fetch_settings(&mut tx, &game_id).await?;
            match imposter::remove_player(
                &mut tx,
                &game_id,
                &player.id,
                &settings,
                &state.timing,
                imposter::now_ms(),
            )
            .await?
            {
                Some((round, change)) => {
                    let view = imposter::round_view(&mut tx, &round, None).await?;
                    let voter_ids = imposter::voter_ids(&mut tx, &round.id).await?;
                    Some((round, view, voter_ids, change))
                }
                None => None,
            }
        }
    };
    let total = games::list_players(&mut tx, &game_id).await?.len() as i64;
    tx.commit().await?;

    tracing::info!(
        game_id,
        player_id = player.id,
        name = player.name,
        "player removed"
    );
    let (round_number, ready_ids, voter_ids) = match &removed {
        Some((_, view, voter_ids, _)) => (
            Some(view.round_number),
            view.ready_ids.clone(),
            voter_ids.clone(),
        ),
        None => (None, Vec::new(), Vec::new()),
    };
    state.hub.publish(
        &game_id,
        GameEvent::PlayerRemoved {
            player: player.clone(),
            round_number,
            ready_ids,
            voter_ids,
            total,
        },
    );
    if let Some((round, view, _, Some(change))) = removed {
        imposter::routes::announce(&state, &round, &view, change);
    }
    Ok(Json(player))
}
