use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};

use crate::{
    db::BEGIN_WRITE,
    error::{AppError, AppResult},
    games::{self, CreateGameRequest, GameDetail, GameStatus},
    hub::GameEvent,
    state::AppState,
};

/// `POST /api/v1/game`
pub async fn create_game(
    State(state): State<AppState>,
    Json(request): Json<CreateGameRequest>,
) -> AppResult<(StatusCode, Json<GameDetail>)> {
    let game_id = uuid::Uuid::new_v4().to_string();

    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    sqlx::query("INSERT INTO games (id, game_type) VALUES (?, ?)")
        .bind(&game_id)
        .bind(request.game_type())
        .execute(&mut *tx)
        .await?;
    games::insert_settings(&mut tx, &game_id, &request).await?;
    let detail = games::fetch_game_detail(&mut tx, &game_id).await?;
    tx.commit().await?;

    tracing::info!(game_id, game_type = ?detail.game.game_type, "game created");
    Ok((StatusCode::CREATED, Json(detail)))
}

/// `GET /api/v1/game/{game_id}`
pub async fn get_game(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
) -> AppResult<Json<GameDetail>> {
    let mut conn = state.pool.acquire().await?;
    Ok(Json(games::fetch_game_detail(&mut conn, &game_id).await?))
}

/// `POST /api/v1/game/{game_id}/end`
pub async fn end_game(
    State(state): State<AppState>,
    Path(game_id): Path<String>,
) -> AppResult<Json<GameDetail>> {
    let mut tx = state.pool.begin_with(BEGIN_WRITE).await?;
    let game = games::fetch_game(&mut tx, &game_id).await?;
    if game.status == GameStatus::Finished {
        return Err(AppError::conflict("game has already finished"));
    }
    sqlx::query("UPDATE games SET status = 'finished' WHERE id = ?")
        .bind(&game_id)
        .execute(&mut *tx)
        .await?;
    let detail = games::fetch_game_detail(&mut tx, &game_id).await?;
    tx.commit().await?;

    state.hub.publish(&game_id, GameEvent::GameEnded);
    state.hub.close(&game_id);
    Ok(Json(detail))
}
