use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;

use crate::{
    db::BEGIN_WRITE,
    error::{AppError, AppResult},
    games::{self, GameStatus, Player},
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
