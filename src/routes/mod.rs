mod game;
mod player;

use axum::{
    Router,
    routing::{get, post},
};

use crate::{games::imposter, state::AppState, ws};

pub fn router() -> Router<AppState> {
    let api = Router::new()
        .route("/game", post(game::create_game))
        .route("/game/{game_id}", get(game::get_game))
        .route("/game/{game_id}/end", post(game::end_game))
        .route("/game/{game_id}/players", get(player::list_players))
        .route("/game/{game_id}/ws", get(ws::handler))
        .route("/player", post(player::create_player))
        .nest("/game/{game_id}/imposter", imposter::routes::router());

    Router::new()
        .route("/health", get(|| async { "ok" }))
        .nest("/api/v1", api)
}
