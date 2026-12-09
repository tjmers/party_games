//! Server-to-client WebSockets. Both kinds get a `snapshot` message on
//! connect, then every [`GameEvent`] for the game.
//!
//! - `GET /api/v1/game/{game_id}/ws?player_id=...`: when a `player_id` is
//!   given, `round_started` and `mode_chosen` events (and the snapshot)
//!   include that player's secret assignment once the round has a mode:
//!   their prompt, or that they are an imposter.
//! - `GET /api/v1/game/{game_id}/imposter/tv`: a shared screen. Never gets
//!   secrets. Its snapshot lists who has voted, and every phase change is
//!   followed by a `phase_changed` message.
//!
//! Every message carries `server_time` (ms since the Unix epoch) so clients
//! can line their clocks up with the server's for synced countdowns.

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
    games::{
        self, GameStatus, GameType,
        imposter::{self, Phase},
    },
    hub::GameEvent,
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct WsQuery {
    pub player_id: Option<String>,
}

/// Who is on the other end of a socket.
#[derive(Debug, Clone)]
enum Viewer {
    Player(Option<String>),
    Tv,
}

impl Viewer {
    fn player_id(&self) -> Option<&str> {
        match self {
            Viewer::Player(player_id) => player_id.as_deref(),
            Viewer::Tv => None,
        }
    }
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

    let viewer = Viewer::Player(query.player_id);
    Ok(ws.on_upgrade(move |socket| run(socket, state, game_id, viewer)))
}

/// `GET /api/v1/game/{game_id}/imposter/tv`
pub async fn tv_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(game_id): Path<String>,
) -> AppResult<Response> {
    let mut conn = state.pool.acquire().await?;
    imposter::routes::load_game(&mut conn, &game_id).await?;
    drop(conn);

    Ok(ws.on_upgrade(move |socket| run(socket, state, game_id, Viewer::Tv)))
}

async fn run(mut socket: WebSocket, state: AppState, game_id: String, viewer: Viewer) {
    // Subscribe before taking the snapshot so no event can slip in between.
    let mut events = state.hub.subscribe(&game_id);

    let finished = match send_snapshot(&mut socket, &state, &game_id, &viewer).await {
        Ok(finished) => finished,
        Err(()) => {
            state.hub.cleanup(&game_id);
            return;
        }
    };

    if !finished {
        'outer: loop {
            tokio::select! {
                incoming = socket.recv() => match incoming {
                    // Clients don't send commands; pings are answered automatically.
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => {}
                },
                event = events.recv() => match event {
                    Ok(event) => {
                        for message in personalize(&state, &game_id, &viewer, &event).await {
                            if send_json(&mut socket, &message).await.is_err() {
                                break 'outer;
                            }
                        }
                        if matches!(event, GameEvent::GameEnded) {
                            break;
                        }
                        // A kicked player's socket closes. Reconnecting fails, so
                        // their phone sends them back to the join page.
                        if let GameEvent::PlayerRemoved { player, .. } = &event
                            && viewer.player_id() == Some(player.id.as_str())
                        {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(skipped)) => {
                        tracing::warn!(game_id, skipped, "websocket lagged; resending snapshot");
                        if send_snapshot(&mut socket, &state, &game_id, &viewer).await.is_err() {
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
    let mut value = value.clone();
    if let Some(object) = value.as_object_mut() {
        object.insert("server_time".into(), json!(imposter::now_ms()));
    }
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
    viewer: &Viewer,
) -> Result<bool, ()> {
    let snapshot = match build_snapshot(state, game_id, viewer).await {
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

async fn build_snapshot(state: &AppState, game_id: &str, viewer: &Viewer) -> AppResult<Value> {
    let mut conn = state.pool.acquire().await?;
    let game = games::fetch_game_detail(&mut conn, game_id).await?;
    let (round, voter_ids) = match game.game.game_type {
        GameType::Imposter => match imposter::current_round(&mut conn, game_id).await? {
            Some(round) => {
                let view = imposter::round_view(&mut conn, &round, viewer.player_id()).await?;
                let voter_ids = match viewer {
                    Viewer::Tv => imposter::voter_ids(&mut conn, &round.id).await?,
                    Viewer::Player(_) => Vec::new(),
                };
                (Some(view), voter_ids)
            }
            None => (None, Vec::new()),
        },
    };
    Ok(match viewer {
        Viewer::Player(_) => json!({ "type": "snapshot", "game": game, "round": round }),
        Viewer::Tv => json!({
            "type": "snapshot",
            "viewer": "tv",
            "game": game,
            "round": round,
            "voter_ids": voter_ids,
        }),
    })
}

/// Turn a broadcast event into the messages for one socket: a player's
/// private assignment is added to `round_started` (once there is a mode)
/// and `mode_chosen`, and a TV gets a
/// `phase_changed` after each event that moves the round to a new phase.
async fn personalize(
    state: &AppState,
    game_id: &str,
    viewer: &Viewer,
    event: &GameEvent,
) -> Vec<Value> {
    let mut message = serde_json::to_value(event).expect("game events always serialize");
    let assigned_round = match event {
        GameEvent::RoundStarted {
            round_number,
            mode: Some(_),
            ..
        }
        | GameEvent::ModeChosen { round_number, .. } => Some(*round_number),
        _ => None,
    };
    if let (Some(round_number), Some(player_id)) = (assigned_round, viewer.player_id()) {
        match round_assignment(state, game_id, round_number, player_id).await {
            Ok(assignment) => message["assignment"] = json!(assignment),
            Err(e) => tracing::error!(game_id, player_id, error = %e, "failed to load assignment"),
        }
    }
    if viewer.player_id().is_some() {
        return vec![message];
    }

    let mut messages = vec![message];
    if let Viewer::Tv = viewer
        && let Some((round_number, phase)) = phase_change(event)
    {
        messages.push(json!({
            "type": "phase_changed",
            "round_number": round_number,
            "phase": phase,
        }));
    }
    messages
}

/// The phase a round is in right after `event`, for events that change it.
fn phase_change(event: &GameEvent) -> Option<(i64, Phase)> {
    match event {
        GameEvent::RoundStarted {
            round_number,
            phase,
            ..
        } => Some((*round_number, *phase)),
        GameEvent::ModeChosen { round_number, .. } => Some((*round_number, Phase::Answering)),
        GameEvent::VotingStarted { round_number, .. } => Some((*round_number, Phase::Voting)),
        GameEvent::RoundRevealed { result, .. } => Some((result.round_number, Phase::Revealed)),
        _ => None,
    }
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
