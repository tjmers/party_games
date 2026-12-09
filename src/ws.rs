//! `GET /api/v1/game/{game_id}/ws?player_id=...`
//!
//! Server-to-client only. On connect the socket gets a `snapshot` message,
//! then every [`GameEvent`] for the game. When a `player_id` is given,
//! `round_started` events (and the snapshot) include that player's secret
//! assignment: their prompt, or that they are an imposter.

use axum::{
    extract::{
        Path, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use crate::{
    error::AppResult,
    games::{self, GameStatus, GameType, imposter},
    hub::GameEvent,
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct WsQuery {
    pub player_id: Option<String>,
}

pub async fn handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(game_id): Path<String>,
    Query(query): Query<WsQuery>,
) -> AppResult<Response> {
    // Validate before upgrading so bad requests get a normal HTTP error.
    let mut conn = state.pool.acquire().await?;
    games::fetch_game(&mut conn, &game_id).await?;
    if let Some(player_id) = &query.player_id {
        games::fetch_player_in_game(&mut conn, &game_id, player_id).await?;
    }
    drop(conn);

    Ok(ws.on_upgrade(move |socket| run(socket, state, game_id, query.player_id)))
}

async fn run(mut socket: WebSocket, state: AppState, game_id: String, player_id: Option<String>) {
    // Subscribe before taking the snapshot so no event can slip in between.
    let mut events = state.hub.subscribe(&game_id);

    let finished = match send_snapshot(&mut socket, &state, &game_id, player_id.as_deref()).await {
        Ok(finished) => finished,
        Err(()) => {
            state.hub.cleanup(&game_id);
            return;
        }
    };

    if !finished {
        loop {
            tokio::select! {
                incoming = socket.recv() => match incoming {
                    // Clients don't send commands; pings are answered automatically.
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => {}
                },
                event = events.recv() => match event {
                    Ok(event) => {
                        let ended = matches!(event, GameEvent::GameEnded);
                        let message = personalize(&state, &game_id, player_id.as_deref(), &event).await;
                        if send_json(&mut socket, &message).await.is_err() || ended {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(skipped)) => {
                        tracing::warn!(game_id, skipped, "websocket lagged; resending snapshot");
                        if send_snapshot(&mut socket, &state, &game_id, player_id.as_deref()).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Closed) => break,
                },
            }
        }
    }

    let _ = socket.send(Message::Close(None)).await;
    drop(events);
    state.hub.cleanup(&game_id);
}

async fn send_json(socket: &mut WebSocket, value: &Value) -> Result<(), ()> {
    socket
        .send(Message::Text(value.to_string().into()))
        .await
        .map_err(|_| ())
}

/// Send the full current state. Returns whether the game has finished.
async fn send_snapshot(
    socket: &mut WebSocket,
    state: &AppState,
    game_id: &str,
    player_id: Option<&str>,
) -> Result<bool, ()> {
    let snapshot = match build_snapshot(state, game_id, player_id).await {
        Ok(snapshot) => snapshot,
        Err(e) => {
            tracing::error!(game_id, error = %e, "failed to build websocket snapshot");
            let _ = send_json(socket, &json!({ "type": "error", "error": e.to_string() })).await;
            return Err(());
        }
    };
    let finished = snapshot["game"]["status"] == json!(GameStatus::Finished);
    send_json(socket, &snapshot).await?;
    Ok(finished)
}

async fn build_snapshot(
    state: &AppState,
    game_id: &str,
    player_id: Option<&str>,
) -> AppResult<Value> {
    let mut conn = state.pool.acquire().await?;
    let game = games::fetch_game_detail(&mut conn, game_id).await?;
    let round = match game.game.game_type {
        GameType::Imposter => match imposter::current_round(&mut conn, game_id).await? {
            Some(round) => Some(imposter::round_view(&mut conn, &round, player_id).await?),
            None => None,
        },
    };
    Ok(json!({ "type": "snapshot", "game": game, "round": round }))
}

/// Turn a broadcast event into the message for one socket, adding the
/// player's private assignment to `round_started`.
async fn personalize(
    state: &AppState,
    game_id: &str,
    player_id: Option<&str>,
    event: &GameEvent,
) -> Value {
    if let (GameEvent::RoundStarted { round_number }, Some(player_id)) = (event, player_id) {
        match round_assignment(state, game_id, *round_number, player_id).await {
            Ok(assignment) => {
                return json!({
                    "type": "round_started",
                    "round_number": round_number,
                    "assignment": assignment,
                });
            }
            Err(e) => tracing::error!(game_id, player_id, error = %e, "failed to load assignment"),
        }
    }
    serde_json::to_value(event).expect("game events always serialize")
}

async fn round_assignment(
    state: &AppState,
    game_id: &str,
    round_number: i64,
    player_id: &str,
) -> AppResult<imposter::Assignment> {
    let mut conn = state.pool.acquire().await?;
    let round = imposter::round_by_number(&mut conn, game_id, round_number).await?;
    imposter::assignment(&mut conn, &round, player_id).await
}
