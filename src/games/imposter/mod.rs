//! The "imposter" game.
//!
//! Each round, `num_imposters` players are secretly chosen as imposters.
//! Everyone else is shown the same yes/no prompt. Players answer in person
//! (thumbs up/down), then vote on who they think an imposter is.
//!
//! A round moves through `answering` -> `voting` -> `revealed`. The game
//! runs for `num_rounds` rounds and finishes when the last one is revealed.

pub mod logic;
pub mod routes;

use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use self::logic::VoteTally;
use crate::{
    error::{AppError, AppResult},
    games::{self, Game},
};

pub const MAX_IMPOSTERS: u32 = 10;
pub const MAX_ROUNDS: u32 = 50;
/// The minimum number of non-imposters a round needs.
pub const MIN_CREWMATES: usize = 2;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, sqlx::FromRow)]
pub struct ImposterSettings {
    pub num_imposters: u32,
    pub num_rounds: u32,
}

impl ImposterSettings {
    pub fn validate(&self) -> AppResult<()> {
        if !(1..=MAX_IMPOSTERS).contains(&self.num_imposters) {
            return Err(AppError::bad_request(format!(
                "num_imposters must be between 1 and {MAX_IMPOSTERS}"
            )));
        }
        if !(1..=MAX_ROUNDS).contains(&self.num_rounds) {
            return Err(AppError::bad_request(format!(
                "num_rounds must be between 1 and {MAX_ROUNDS}"
            )));
        }
        Ok(())
    }

    /// Whether `round` is the game's final round.
    pub fn is_last_round(&self, round: &Round) -> bool {
        round.round_number >= i64::from(self.num_rounds)
    }

    /// The fewest players needed to start a round.
    pub fn min_players(&self) -> usize {
        self.num_imposters as usize + MIN_CREWMATES
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Phase {
    Answering,
    Voting,
    Revealed,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Round {
    pub id: String,
    pub game_id: String,
    pub round_number: i64,
    pub prompt_id: i64,
    pub phase: Phase,
}

/// What one player is told for a round. `prompt` is `None` for imposters.
#[derive(Debug, Clone, Serialize)]
pub struct Assignment {
    pub player_id: String,
    pub is_imposter: bool,
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Vote {
    pub voter_id: String,
    pub target_id: String,
}

/// Everything revealed at the end of a round.
#[derive(Debug, Clone, Serialize)]
pub struct RoundResult {
    pub round_number: i64,
    pub prompt: String,
    pub imposter_ids: Vec<String>,
    pub votes: Vec<Vote>,
    pub tally: Vec<VoteTally>,
    pub most_voted: Vec<String>,
    pub imposters_caught: bool,
}

/// The state of a round as seen by a client. `assignment` is only present
/// when a `player_id` was supplied; `result` only once the round is revealed.
#[derive(Debug, Clone, Serialize)]
pub struct RoundView {
    pub round_number: i64,
    pub phase: Phase,
    pub votes_cast: i64,
    pub total_players: i64,
    pub assignment: Option<Assignment>,
    pub result: Option<RoundResult>,
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

pub async fn insert_settings(
    conn: &mut SqliteConnection,
    game_id: &str,
    settings: &ImposterSettings,
) -> AppResult<()> {
    settings.validate()?;
    sqlx::query("INSERT INTO imposter_games (game_id, num_imposters, num_rounds) VALUES (?, ?, ?)")
        .bind(game_id)
        .bind(settings.num_imposters)
        .bind(settings.num_rounds)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn fetch_settings(
    conn: &mut SqliteConnection,
    game_id: &str,
) -> AppResult<ImposterSettings> {
    sqlx::query_as::<_, ImposterSettings>(
        "SELECT num_imposters, num_rounds FROM imposter_games WHERE game_id = ?",
    )
    .bind(game_id)
    .fetch_optional(conn)
    .await?
    .ok_or_else(|| AppError::not_found(format!("imposter settings for game {game_id} not found")))
}

// ---------------------------------------------------------------------------
// Round queries
// ---------------------------------------------------------------------------

/// The latest round of a game, whatever its phase.
pub async fn current_round(conn: &mut SqliteConnection, game_id: &str) -> AppResult<Option<Round>> {
    Ok(sqlx::query_as::<_, Round>(
        "SELECT id, game_id, round_number, prompt_id, phase FROM imposter_rounds
         WHERE game_id = ? ORDER BY round_number DESC LIMIT 1",
    )
    .bind(game_id)
    .fetch_optional(conn)
    .await?)
}

pub async fn require_current_round(conn: &mut SqliteConnection, game_id: &str) -> AppResult<Round> {
    current_round(conn, game_id)
        .await?
        .ok_or_else(|| AppError::not_found("no round has been started yet"))
}

pub async fn round_by_number(
    conn: &mut SqliteConnection,
    game_id: &str,
    round_number: i64,
) -> AppResult<Round> {
    sqlx::query_as::<_, Round>(
        "SELECT id, game_id, round_number, prompt_id, phase FROM imposter_rounds
         WHERE game_id = ? AND round_number = ?",
    )
    .bind(game_id)
    .bind(round_number)
    .fetch_optional(conn)
    .await?
    .ok_or_else(|| AppError::not_found(format!("round {round_number} not found")))
}

async fn count_votes(conn: &mut SqliteConnection, round_id: &str) -> AppResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT COUNT(*) FROM imposter_votes WHERE round_id = ?")
            .bind(round_id)
            .fetch_one(conn)
            .await?,
    )
}

async fn count_players(conn: &mut SqliteConnection, game_id: &str) -> AppResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT COUNT(*) FROM players WHERE game_id = ?")
            .bind(game_id)
            .fetch_one(conn)
            .await?,
    )
}

async fn imposter_ids(conn: &mut SqliteConnection, round_id: &str) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT player_id FROM imposter_round_imposters WHERE round_id = ? ORDER BY player_id",
    )
    .bind(round_id)
    .fetch_all(conn)
    .await?)
}

/// Players who have voted this round, in a stable order. Not whom they voted for.
pub async fn voter_ids(conn: &mut SqliteConnection, round_id: &str) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT voter_id FROM imposter_votes WHERE round_id = ? ORDER BY voter_id",
    )
    .bind(round_id)
    .fetch_all(conn)
    .await?)
}

async fn prompt_text(conn: &mut SqliteConnection, prompt_id: i64) -> AppResult<String> {
    Ok(
        sqlx::query_scalar("SELECT text FROM imposter_prompts WHERE id = ?")
            .bind(prompt_id)
            .fetch_one(conn)
            .await?,
    )
}

/// What `player_id` should see this round. Fails if they aren't in the game.
pub async fn assignment(
    conn: &mut SqliteConnection,
    round: &Round,
    player_id: &str,
) -> AppResult<Assignment> {
    games::fetch_player_in_game(conn, &round.game_id, player_id).await?;
    let is_imposter: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM imposter_round_imposters WHERE round_id = ? AND player_id = ?)",
    )
    .bind(&round.id)
    .bind(player_id)
    .fetch_one(&mut *conn)
    .await?;
    let prompt = if is_imposter {
        None
    } else {
        Some(prompt_text(conn, round.prompt_id).await?)
    };
    Ok(Assignment {
        player_id: player_id.to_string(),
        is_imposter,
        prompt,
    })
}

pub async fn round_result(conn: &mut SqliteConnection, round: &Round) -> AppResult<RoundResult> {
    let prompt = prompt_text(conn, round.prompt_id).await?;
    let imposter_ids = imposter_ids(conn, &round.id).await?;
    let votes = sqlx::query_as::<_, Vote>(
        "SELECT voter_id, target_id FROM imposter_votes WHERE round_id = ? ORDER BY voter_id",
    )
    .bind(&round.id)
    .fetch_all(&mut *conn)
    .await?;

    let pairs: Vec<(String, String)> = votes
        .iter()
        .map(|v| (v.voter_id.clone(), v.target_id.clone()))
        .collect();
    let outcome = logic::tally_votes(&pairs, &imposter_ids);

    Ok(RoundResult {
        round_number: round.round_number,
        prompt,
        imposter_ids,
        votes,
        tally: outcome.tally,
        most_voted: outcome.most_voted,
        imposters_caught: outcome.imposters_caught,
    })
}

pub async fn round_view(
    conn: &mut SqliteConnection,
    round: &Round,
    player_id: Option<&str>,
) -> AppResult<RoundView> {
    let assignment = match player_id {
        Some(pid) => Some(assignment(conn, round, pid).await?),
        None => None,
    };
    let result = match round.phase {
        Phase::Revealed => Some(round_result(conn, round).await?),
        _ => None,
    };
    Ok(RoundView {
        round_number: round.round_number,
        phase: round.phase,
        votes_cast: count_votes(conn, &round.id).await?,
        total_players: count_players(conn, &round.game_id).await?,
        assignment,
        result,
    })
}

// ---------------------------------------------------------------------------
// Round transitions. Callers run these inside a write transaction.
// ---------------------------------------------------------------------------

/// Start the next round: pick a prompt and the imposters.
pub async fn start_round(
    conn: &mut SqliteConnection,
    game: &Game,
    settings: &ImposterSettings,
) -> AppResult<Round> {
    let previous = current_round(conn, &game.id).await?;
    if let Some(round) = &previous
        && round.phase != Phase::Revealed
    {
        return Err(AppError::conflict(format!(
            "round {} is still in progress",
            round.round_number
        )));
    }
    if let Some(round) = &previous
        && settings.is_last_round(round)
    {
        return Err(AppError::conflict(format!(
            "all {} rounds have been played",
            settings.num_rounds
        )));
    }

    let player_ids: Vec<String> = games::list_players(conn, &game.id)
        .await?
        .into_iter()
        .map(|p| p.id)
        .collect();
    let min_players = settings.min_players();
    if player_ids.len() < min_players {
        return Err(AppError::bad_request(format!(
            "need at least {min_players} players to start a round with {} imposter(s), have {}",
            settings.num_imposters,
            player_ids.len()
        )));
    }

    // Prefer prompts this game hasn't seen yet; recycle once all are used.
    let mut prompt_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM imposter_prompts
         WHERE id NOT IN (SELECT prompt_id FROM imposter_rounds WHERE game_id = ?)",
    )
    .bind(&game.id)
    .fetch_all(&mut *conn)
    .await?;
    if prompt_ids.is_empty() {
        prompt_ids = sqlx::query_scalar("SELECT id FROM imposter_prompts")
            .fetch_all(&mut *conn)
            .await?;
    }

    let (prompt_id, imposters) = {
        let mut rng = rand::rng();
        let prompt_id = *logic::pick_one(&mut rng, &prompt_ids)
            .ok_or_else(|| AppError::conflict("no prompts are available"))?;
        let imposters =
            logic::pick_imposters(&mut rng, &player_ids, settings.num_imposters as usize);
        (prompt_id, imposters)
    };

    let round = Round {
        id: uuid::Uuid::new_v4().to_string(),
        game_id: game.id.clone(),
        round_number: previous.map_or(1, |r| r.round_number + 1),
        prompt_id,
        phase: Phase::Answering,
    };
    sqlx::query(
        "INSERT INTO imposter_rounds (id, game_id, round_number, prompt_id, phase)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&round.id)
    .bind(&round.game_id)
    .bind(round.round_number)
    .bind(round.prompt_id)
    .bind(round.phase)
    .execute(&mut *conn)
    .await?;

    for player_id in &imposters {
        sqlx::query("INSERT INTO imposter_round_imposters (round_id, player_id) VALUES (?, ?)")
            .bind(&round.id)
            .bind(player_id)
            .execute(&mut *conn)
            .await?;
    }

    sqlx::query("UPDATE games SET status = 'in_progress' WHERE id = ? AND status = 'lobby'")
        .bind(&game.id)
        .execute(&mut *conn)
        .await?;

    Ok(round)
}

async fn set_phase(conn: &mut SqliteConnection, round: &mut Round, phase: Phase) -> AppResult<()> {
    sqlx::query("UPDATE imposter_rounds SET phase = ? WHERE id = ?")
        .bind(phase)
        .bind(&round.id)
        .execute(conn)
        .await?;
    round.phase = phase;
    Ok(())
}

/// Close in-person answering and open voting on the current round.
pub async fn start_voting(conn: &mut SqliteConnection, game_id: &str) -> AppResult<Round> {
    let mut round = require_current_round(conn, game_id).await?;
    if round.phase != Phase::Answering {
        return Err(AppError::conflict(format!(
            "round {} is not in the answering phase",
            round.round_number
        )));
    }
    set_phase(conn, &mut round, Phase::Voting).await?;
    Ok(round)
}

/// Record (or change) a vote on the current round. Reveals the round
/// automatically once every player has voted.
pub async fn cast_vote(
    conn: &mut SqliteConnection,
    game_id: &str,
    voter_id: &str,
    target_id: &str,
) -> AppResult<Round> {
    let mut round = require_current_round(conn, game_id).await?;
    if round.phase != Phase::Voting {
        return Err(AppError::conflict(
            "votes can only be cast during the voting phase",
        ));
    }
    games::fetch_player_in_game(conn, game_id, voter_id).await?;
    games::fetch_player_in_game(conn, game_id, target_id).await?;
    if voter_id == target_id {
        return Err(AppError::bad_request("players cannot vote for themselves"));
    }

    sqlx::query(
        "INSERT INTO imposter_votes (round_id, voter_id, target_id) VALUES (?, ?, ?)
         ON CONFLICT (round_id, voter_id) DO UPDATE SET target_id = excluded.target_id",
    )
    .bind(&round.id)
    .bind(voter_id)
    .bind(target_id)
    .execute(&mut *conn)
    .await?;

    if count_votes(conn, &round.id).await? >= count_players(conn, game_id).await? {
        set_phase(conn, &mut round, Phase::Revealed).await?;
    }
    Ok(round)
}

/// End voting early and reveal the current round.
pub async fn reveal(conn: &mut SqliteConnection, game_id: &str) -> AppResult<Round> {
    let mut round = require_current_round(conn, game_id).await?;
    if round.phase != Phase::Voting {
        return Err(AppError::conflict(format!(
            "round {} is not in the voting phase",
            round.round_number
        )));
    }
    set_phase(conn, &mut round, Phase::Revealed).await?;
    Ok(round)
}
