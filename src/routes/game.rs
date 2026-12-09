use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};

use crate::{
    db::BEGIN_WRITE,
    error::AppResult,
    games::{self, CreateGameRequest, GameDetail},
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
