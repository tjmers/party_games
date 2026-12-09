mod game;
mod player;

use axum::{
    Json, Router,
    http::StatusCode,
    routing::{delete, get, post},
};
use serde_json::json;

use crate::{games::imposter, state::AppState, ws};

pub fn router() -> Router<AppState> {
    let api = Router::new()
        .route("/game", post(game::create_game))
        .route("/game/{game_id}", get(game::get_game))
        .route("/game/{game_id}/players", get(player::list_players))
        .route(
            "/game/{game_id}/players/{name}",
            delete(player::remove_player),
        )
        .route("/game/{game_id}/ws", get(ws::handler))
        .route("/player", post(player::create_player))
        .route("/imposter/modes", get(imposter::routes::list_modes))
        .nest("/game/{game_id}/imposter", imposter::routes::router())
        // Keep unknown API paths as JSON 404s rather than falling through
        // to the frontend's index.html.
        .fallback(|| async { (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))) });

    Router::new()
        .route("/health", get(|| async { "ok" }))
        .nest("/api/v1", api)
}
