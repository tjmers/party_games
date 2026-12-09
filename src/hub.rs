use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use serde::Serialize;
use tokio::sync::broadcast;

use crate::games::{Player, imposter::RoundResult};

const CHANNEL_CAPACITY: usize = 64;

/// Events broadcast to every WebSocket subscribed to a game.
///
/// These never carry secret information (who the imposters are, or the
/// prompt). Sockets personalize `RoundStarted` for their own player.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GameEvent {
    PlayerJoined {
        player: Player,
    },
    RoundStarted {
        round_number: i64,
    },
    VotingStarted {
        round_number: i64,
    },
    VoteCast {
        round_number: i64,
        /// Who voted (never whom they voted for).
        voter_id: String,
        votes: i64,
        total: i64,
    },
    RoundRevealed {
        result: RoundResult,
    },
    GameEnded,
}

/// Fan-out of game events to connected WebSockets, one channel per game.
#[derive(Clone, Default)]
pub struct Hub {
    channels: Arc<Mutex<HashMap<String, broadcast::Sender<GameEvent>>>>,
}

impl Hub {
    pub fn subscribe(&self, game_id: &str) -> broadcast::Receiver<GameEvent> {
        let mut channels = self.channels.lock().expect("hub lock poisoned");
        channels
            .entry(game_id.to_string())
            .or_insert_with(|| broadcast::channel(CHANNEL_CAPACITY).0)
            .subscribe()
    }

    /// Send an event to everyone watching `game_id`. A no-op when nobody is.
    pub fn publish(&self, game_id: &str, event: GameEvent) {
        let channels = self.channels.lock().expect("hub lock poisoned");
        if let Some(tx) = channels.get(game_id) {
            // An error only means there are no receivers right now.
            let _ = tx.send(event);
        }
    }

    /// Drop the channel for a game. Receivers drain buffered events, then close.
    pub fn close(&self, game_id: &str) {
        self.channels
            .lock()
            .expect("hub lock poisoned")
            .remove(game_id);
    }

    /// Drop the channel for a game if nobody is subscribed any more.
    pub fn cleanup(&self, game_id: &str) {
        let mut channels = self.channels.lock().expect("hub lock poisoned");
        if channels
            .get(game_id)
            .is_some_and(|tx| tx.receiver_count() == 0)
        {
            channels.remove(game_id);
        }
    }
}
