use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use serde::Serialize;
use tokio::sync::broadcast;

use crate::games::{
    Player,
    imposter::{Answer, Mode, Phase, RoundResult},
};

const CHANNEL_CAPACITY: usize = 64;

/// Events broadcast to every WebSocket subscribed to a game.
///
/// These never carry secret information (who the imposters are, or the
/// prompt before voting opens). Sockets personalize `RoundStarted` and
/// `ModeChosen` for their own player.
///
/// Times are milliseconds since the Unix epoch on the server's clock. Every
/// socket message also carries `server_time` so clients can correct for
/// their own clock.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GameEvent {
    PlayerJoined {
        player: Player,
    },
    /// A player was kicked. The counts are the current round's after
    /// removing them (their ready and votes, and votes cast for them, are
    /// gone), with `round_number` `None` before the first round.
    PlayerRemoved {
        player: Player,
        round_number: Option<i64>,
        ready_ids: Vec<String>,
        /// Who has submitted a vote (never whom they voted for).
        voter_ids: Vec<String>,
        total: i64,
    },
    /// A round started: in `choosing` while `chooser_id` picks the set's
    /// mode from `choices`, or straight in `answering` when the mode is
    /// already known (later rounds of a set, the written final, or a game
    /// with only one mode).
    RoundStarted {
        round_number: i64,
        phase: Phase,
        set_number: i64,
        round_in_set: i64,
        chooser_id: Option<String>,
        choices: Vec<Mode>,
        mode: Option<Mode>,
        /// When choosing, or reading, runs out.
        deadline: Option<i64>,
    },
    /// The round's mode was picked (by the chooser, or at random when time
    /// ran out). Reading starts.
    ModeChosen {
        round_number: i64,
        mode: Mode,
        /// When reading time runs out.
        deadline: Option<i64>,
    },
    PlayerReady {
        round_number: i64,
        player_id: String,
        ready: i64,
        total: i64,
    },
    /// Everyone answers at once at `answer_at`. Voting opens at
    /// `voting_at`. Written rounds skip this.
    CountdownStarted {
        round_number: i64,
        answer_at: i64,
        voting_at: i64,
    },
    VotingStarted {
        round_number: i64,
        /// When voting closes.
        deadline: Option<i64>,
        /// The innocents' prompt.
        prompt: Option<String>,
        /// Everyone's answers, in written rounds.
        answers: Vec<Answer>,
    },
    /// A vote was submitted (selections aren't announced).
    VoteCast {
        round_number: i64,
        /// Who voted (never whom they voted for).
        voter_id: String,
        votes: i64,
        total: i64,
    },
    RoundRevealed {
        result: RoundResult,
        /// When the next round starts; `None` after the last round.
        next_round_at: Option<i64>,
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
