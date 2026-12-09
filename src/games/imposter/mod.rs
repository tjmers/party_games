//! The "imposter" game.
//!
//! Each round, `num_imposters` players are secretly chosen as imposters.
//! Everyone else is shown the same prompt. Players answer in person, in the
//! way the round's [`Mode`] says (raising a hand, pointing at someone,
//! holding up fingers, grabbing an object or acting it out), then vote on
//! who they think an imposter is.
//!
//! A round moves through `choosing` -> `answering` -> `voting` -> `revealed`,
//! driven by timers set when the game is created:
//!
//! - `choosing`: a player picks the round's mode from the game's enabled
//!   modes. Choosers are drawn at random without replacement: nobody picks
//!   twice until everyone has picked once. If `choose_seconds` runs out, a
//!   mode is picked at random. Games with a single mode skip this phase.
//! - `answering`: players read their question and press ready. Once all are
//!   ready, or `read_seconds` runs out, a countdown starts that ends at
//!   `answer_at`, when everyone answers at once. Voting opens
//!   [`Timing::show_ms`] later.
//! - `voting`: players select someone and submit. Once all have submitted,
//!   or `vote_seconds` runs out, the round is revealed. Selections that were
//!   never submitted count as votes.
//! - `revealed`: the results stay up for `results_seconds`, then the next
//!   round starts.
//!
//! The game runs for `num_rounds` rounds and finishes when the last one is
//! revealed. [`timers`] fires the deadlines.

pub mod logic;
pub mod prompts;
pub mod routes;
pub mod timers;

use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use self::logic::VoteTally;
use crate::{
    error::{AppError, AppResult},
    games::{self, Game},
};

pub const MAX_IMPOSTERS: u32 = 10;
pub const MAX_PLAYERS: i64 = 32;
pub const MAX_ROUNDS: u32 = 50;
/// The minimum number of non-imposters a round needs.
pub const MIN_CREWMATES: usize = 2;
/// Allowed range for each of the timer settings, in seconds.
pub const MIN_TIMER_SECONDS: u32 = 3;
pub const MAX_TIMER_SECONDS: u32 = 300;

/// How players answer a round's prompt. The catalog, with which modes are
/// enabled by default, is the `imposter_modes` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
pub enum Mode {
    /// Raise your hand (or not).
    RaiseHand,
    /// Point at someone.
    Point,
    /// Hold up a number of fingers.
    Fingers,
    /// Grab an object.
    Object,
    /// Act something out.
    Emote,
}

/// A row of the mode catalog.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct ModeInfo {
    pub id: Mode,
    pub name: String,
    pub enabled_by_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct ImposterSettings {
    pub num_imposters: u32,
    pub num_rounds: u32,
    /// The modes rounds can be played in. Left out or empty when creating a
    /// game, the modes enabled by default.
    #[serde(default)]
    #[sqlx(skip)]
    pub modes: Vec<Mode>,
    /// How long the chooser gets to pick the round's mode.
    #[serde(default = "default_choose_seconds")]
    pub choose_seconds: u32,
    /// How long players get to read their question before the countdown.
    #[serde(default = "default_read_seconds")]
    pub read_seconds: u32,
    /// How long voting stays open.
    #[serde(default = "default_vote_seconds")]
    pub vote_seconds: u32,
    /// How long the results stay up before the next round starts.
    #[serde(default = "default_results_seconds")]
    pub results_seconds: u32,
}

fn default_choose_seconds() -> u32 {
    15
}

fn default_read_seconds() -> u32 {
    20
}

fn default_vote_seconds() -> u32 {
    30
}

fn default_results_seconds() -> u32 {
    15
}

/// Fixed lengths of the parts of a round that aren't settings, plus the
/// length of a settings "second", so tests can run the timers quickly.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// Milliseconds per second of the timer settings.
    pub second_ms: i64,
    /// From the countdown starting to everyone answering.
    pub countdown_ms: i64,
    /// From everyone answering to voting opening, to look around the room.
    pub show_ms: i64,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            second_ms: 1000,
            countdown_ms: 3000,
            show_ms: 4000,
        }
    }
}

impl Timing {
    fn seconds(&self, seconds: u32) -> i64 {
        i64::from(seconds) * self.second_ms
    }
}

/// Milliseconds since the Unix epoch on the server's clock.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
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
        if self.modes.is_empty() {
            return Err(AppError::bad_request("at least one mode must be enabled"));
        }
        for (name, value) in [
            ("choose_seconds", self.choose_seconds),
            ("read_seconds", self.read_seconds),
            ("vote_seconds", self.vote_seconds),
            ("results_seconds", self.results_seconds),
        ] {
            if !(MIN_TIMER_SECONDS..=MAX_TIMER_SECONDS).contains(&value) {
                return Err(AppError::bad_request(format!(
                    "{name} must be between {MIN_TIMER_SECONDS} and {MAX_TIMER_SECONDS}"
                )));
            }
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

    /// Whether a player picks each round's mode.
    pub fn has_choice(&self) -> bool {
        self.modes.len() > 1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Phase {
    Choosing,
    Answering,
    Voting,
    Revealed,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Round {
    pub id: String,
    pub game_id: String,
    pub round_number: i64,
    pub phase: Phase,
    /// Who picks the mode. `None` when the game has only one mode.
    pub chooser_id: Option<String>,
    /// `None` while choosing.
    pub mode: Option<Mode>,
    /// `None` while choosing.
    pub prompt_id: Option<i64>,
    /// When the round's current step ends (ms since the epoch): choosing, reading,
    /// the countdown plus showing answers, voting, or the results before the
    /// next round. `None` once revealed if there is no next round.
    pub deadline: Option<i64>,
    /// When the countdown reaches zero, once it has started.
    pub answer_at: Option<i64>,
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

/// A player's own vote in the current round.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct OwnVote {
    pub target_id: String,
    /// False while it is only a selection.
    pub submitted: bool,
}

/// Everything revealed at the end of a round.
#[derive(Debug, Clone, Serialize)]
pub struct RoundResult {
    pub round_number: i64,
    pub mode: Mode,
    pub prompt: String,
    pub imposter_ids: Vec<String>,
    pub votes: Vec<Vote>,
    pub tally: Vec<VoteTally>,
    pub most_voted: Vec<String>,
    pub imposters_caught: bool,
}

/// The state of a round as seen by a client. `assignment` and `own_vote`
/// are only present when a `player_id` was supplied (and `assignment` only
/// once the mode is chosen); `result` only once the round is revealed.
#[derive(Debug, Clone, Serialize)]
pub struct RoundView {
    pub round_number: i64,
    pub phase: Phase,
    pub chooser_id: Option<String>,
    pub mode: Option<Mode>,
    pub deadline: Option<i64>,
    pub answer_at: Option<i64>,
    /// Players who have read their question, in a stable order.
    pub ready_ids: Vec<String>,
    /// Submitted votes (selections don't count).
    pub votes_cast: i64,
    pub total_players: i64,
    pub assignment: Option<Assignment>,
    pub own_vote: Option<OwnVote>,
    pub result: Option<RoundResult>,
}

/// What a transition did to a round, so callers know what to announce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    RoundStarted,
    ModeChosen,
    CountdownStarted,
    VotingStarted,
    Revealed { game_finished: bool },
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

pub async fn insert_settings(
    conn: &mut SqliteConnection,
    game_id: &str,
    settings: &ImposterSettings,
) -> AppResult<()> {
    let mut settings = settings.clone();
    if settings.modes.is_empty() {
        settings.modes = default_modes(conn).await?;
    }
    settings.validate()?;
    sqlx::query(
        "INSERT INTO imposter_games
             (game_id, num_imposters, num_rounds, choose_seconds, read_seconds, vote_seconds,
              results_seconds)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(game_id)
    .bind(settings.num_imposters)
    .bind(settings.num_rounds)
    .bind(settings.choose_seconds)
    .bind(settings.read_seconds)
    .bind(settings.vote_seconds)
    .bind(settings.results_seconds)
    .execute(&mut *conn)
    .await?;
    for mode in &settings.modes {
        sqlx::query("INSERT OR IGNORE INTO imposter_game_modes (game_id, mode) VALUES (?, ?)")
            .bind(game_id)
            .bind(mode)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Every mode, in display order.
pub async fn list_modes(conn: &mut SqliteConnection) -> AppResult<Vec<ModeInfo>> {
    Ok(sqlx::query_as::<_, ModeInfo>(
        "SELECT id, name, enabled_by_default FROM imposter_modes ORDER BY sort_order",
    )
    .fetch_all(conn)
    .await?)
}

/// The modes a new game gets when it doesn't name any.
async fn default_modes(conn: &mut SqliteConnection) -> AppResult<Vec<Mode>> {
    Ok(list_modes(conn)
        .await?
        .into_iter()
        .filter(|m| m.enabled_by_default)
        .map(|m| m.id)
        .collect())
}

pub async fn fetch_settings(
    conn: &mut SqliteConnection,
    game_id: &str,
) -> AppResult<ImposterSettings> {
    let mut settings = sqlx::query_as::<_, ImposterSettings>(
        "SELECT num_imposters, num_rounds, choose_seconds, read_seconds, vote_seconds,
                results_seconds
         FROM imposter_games WHERE game_id = ?",
    )
    .bind(game_id)
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| {
        AppError::not_found(format!("imposter settings for game {game_id} not found"))
    })?;
    settings.modes = sqlx::query_scalar(
        "SELECT gm.mode FROM imposter_game_modes gm
         JOIN imposter_modes m ON m.id = gm.mode
         WHERE gm.game_id = ? ORDER BY m.sort_order",
    )
    .bind(game_id)
    .fetch_all(conn)
    .await?;
    Ok(settings)
}

// ---------------------------------------------------------------------------
// Round queries
// ---------------------------------------------------------------------------

/// The latest round of a game, whatever its phase.
pub async fn current_round(conn: &mut SqliteConnection, game_id: &str) -> AppResult<Option<Round>> {
    Ok(sqlx::query_as::<_, Round>(
        "SELECT id, game_id, round_number, phase, chooser_id, mode, prompt_id, deadline,
                answer_at
         FROM imposter_rounds WHERE game_id = ? ORDER BY round_number DESC LIMIT 1",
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
        "SELECT id, game_id, round_number, phase, chooser_id, mode, prompt_id, deadline,
                answer_at
         FROM imposter_rounds WHERE game_id = ? AND round_number = ?",
    )
    .bind(game_id)
    .bind(round_number)
    .fetch_optional(conn)
    .await?
    .ok_or_else(|| AppError::not_found(format!("round {round_number} not found")))
}

/// Submitted votes this round.
async fn count_votes(conn: &mut SqliteConnection, round_id: &str) -> AppResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT COUNT(*) FROM imposter_votes WHERE round_id = ? AND submitted")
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

/// Players who have submitted a vote this round, in a stable order. Not
/// whom they voted for.
pub async fn voter_ids(conn: &mut SqliteConnection, round_id: &str) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT voter_id FROM imposter_votes WHERE round_id = ? AND submitted ORDER BY voter_id",
    )
    .bind(round_id)
    .fetch_all(conn)
    .await?)
}

/// Players who have read their question this round, in a stable order.
pub async fn ready_ids(conn: &mut SqliteConnection, round_id: &str) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT player_id FROM imposter_ready WHERE round_id = ? ORDER BY player_id",
    )
    .bind(round_id)
    .fetch_all(conn)
    .await?)
}

async fn own_vote(
    conn: &mut SqliteConnection,
    round_id: &str,
    voter_id: &str,
) -> AppResult<Option<OwnVote>> {
    Ok(sqlx::query_as::<_, OwnVote>(
        "SELECT target_id, submitted FROM imposter_votes WHERE round_id = ? AND voter_id = ?",
    )
    .bind(round_id)
    .bind(voter_id)
    .fetch_optional(conn)
    .await?)
}

async fn prompt_text(conn: &mut SqliteConnection, round: &Round) -> AppResult<String> {
    let prompt_id = round.prompt_id.ok_or_else(|| {
        AppError::conflict(format!("round {} has no prompt yet", round.round_number))
    })?;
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
        Some(prompt_text(conn, round).await?)
    };
    Ok(Assignment {
        player_id: player_id.to_string(),
        is_imposter,
        prompt,
    })
}

pub async fn round_result(conn: &mut SqliteConnection, round: &Round) -> AppResult<RoundResult> {
    let prompt = prompt_text(conn, round).await?;
    let mode = round.mode.ok_or_else(|| {
        AppError::conflict(format!("round {} has no mode yet", round.round_number))
    })?;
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
        mode,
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
    let (assignment, own_vote) = match player_id {
        Some(pid) => {
            games::fetch_player_in_game(conn, &round.game_id, pid).await?;
            let assignment = match round.phase {
                Phase::Choosing => None,
                _ => Some(assignment(conn, round, pid).await?),
            };
            (assignment, own_vote(conn, &round.id, pid).await?)
        }
        None => (None, None),
    };
    let result = match round.phase {
        Phase::Revealed => Some(round_result(conn, round).await?),
        _ => None,
    };
    Ok(RoundView {
        round_number: round.round_number,
        phase: round.phase,
        chooser_id: round.chooser_id.clone(),
        mode: round.mode,
        deadline: round.deadline,
        answer_at: round.answer_at,
        ready_ids: ready_ids(conn, &round.id).await?,
        votes_cast: count_votes(conn, &round.id).await?,
        total_players: count_players(conn, &round.game_id).await?,
        assignment,
        own_vote,
        result,
    })
}

// ---------------------------------------------------------------------------
// Round transitions. Callers run these inside a write transaction, passing
// the current time from [`now_ms`].
// ---------------------------------------------------------------------------

/// Start the next round. With more than one mode, a chooser is drawn and
/// the round waits for them to pick; otherwise it goes straight to
/// answering in the game's only mode.
pub async fn start_round(
    conn: &mut SqliteConnection,
    game: &Game,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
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

    let player_count = count_players(conn, &game.id).await? as usize;
    let min_players = settings.min_players();
    if player_count < min_players {
        return Err(AppError::bad_request(format!(
            "need at least {min_players} players to start a round with {} imposter(s), have {}",
            settings.num_imposters, player_count
        )));
    }

    let chooser_id = if settings.has_choice() {
        let counts = chooser_counts(conn, &game.id).await?;
        logic::pick_chooser(&mut rand::rng(), &counts).cloned()
    } else {
        None
    };

    let mut round = Round {
        id: uuid::Uuid::new_v4().to_string(),
        game_id: game.id.clone(),
        round_number: previous.map_or(1, |r| r.round_number + 1),
        phase: Phase::Choosing,
        chooser_id,
        mode: None,
        prompt_id: None,
        deadline: Some(now + timing.seconds(settings.choose_seconds)),
        answer_at: None,
    };
    sqlx::query(
        "INSERT INTO imposter_rounds (id, game_id, round_number, phase, chooser_id, deadline)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&round.id)
    .bind(&round.game_id)
    .bind(round.round_number)
    .bind(round.phase)
    .bind(&round.chooser_id)
    .bind(round.deadline)
    .execute(&mut *conn)
    .await?;

    sqlx::query("UPDATE games SET status = 'in_progress' WHERE id = ? AND status = 'lobby'")
        .bind(&game.id)
        .execute(&mut *conn)
        .await?;

    if !settings.has_choice() {
        let mode = *settings
            .modes
            .first()
            .ok_or_else(|| AppError::conflict("the game has no modes enabled"))?;
        begin_answering(conn, &mut round, settings, mode, timing, now).await?;
    }
    Ok(round)
}

/// Every player in the game with how many rounds they have picked the mode
/// for, in join order.
async fn chooser_counts(
    conn: &mut SqliteConnection,
    game_id: &str,
) -> AppResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT p.id, COUNT(r.id) FROM players p
         LEFT JOIN imposter_rounds r ON r.game_id = p.game_id AND r.chooser_id = p.id
         WHERE p.game_id = ?
         GROUP BY p.id ORDER BY p.created_at, p.rowid",
    )
    .bind(game_id)
    .fetch_all(conn)
    .await?)
}

/// The chooser picks the round's mode, which starts reading.
pub async fn choose_mode(
    conn: &mut SqliteConnection,
    game_id: &str,
    player_id: &str,
    mode: Mode,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<(Round, Change)> {
    let mut round = require_current_round(conn, game_id).await?;
    if round.phase != Phase::Choosing {
        return Err(AppError::conflict(format!(
            "round {} already has a mode",
            round.round_number
        )));
    }
    games::fetch_player_in_game(conn, game_id, player_id).await?;
    if round.chooser_id.as_deref() != Some(player_id) {
        return Err(AppError::conflict("it's not your turn to choose the mode"));
    }
    if !settings.modes.contains(&mode) {
        return Err(AppError::bad_request(
            "that mode isn't enabled in this game",
        ));
    }
    begin_answering(conn, &mut round, settings, mode, timing, now).await?;
    Ok((round, Change::ModeChosen))
}

/// Set the round's mode, pick a prompt in that mode and the imposters, and
/// start the reading timer.
async fn begin_answering(
    conn: &mut SqliteConnection,
    round: &mut Round,
    settings: &ImposterSettings,
    mode: Mode,
    timing: &Timing,
    now: i64,
) -> AppResult<()> {
    // Prefer prompts this game hasn't seen yet; recycle once all are used.
    let mut prompt_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM imposter_prompts
         WHERE mode = ?
           AND id NOT IN (SELECT prompt_id FROM imposter_rounds
                          WHERE game_id = ? AND prompt_id IS NOT NULL)",
    )
    .bind(mode)
    .bind(&round.game_id)
    .fetch_all(&mut *conn)
    .await?;
    if prompt_ids.is_empty() {
        prompt_ids = sqlx::query_scalar("SELECT id FROM imposter_prompts WHERE mode = ?")
            .bind(mode)
            .fetch_all(&mut *conn)
            .await?;
    }
    let player_ids: Vec<String> = games::list_players(conn, &round.game_id)
        .await?
        .into_iter()
        .map(|p| p.id)
        .collect();
    if player_ids.len() < settings.min_players() {
        return Err(AppError::bad_request("not enough players for this round"));
    }

    let (prompt_id, imposters) = {
        let mut rng = rand::rng();
        let prompt_id = *logic::pick_one(&mut rng, &prompt_ids)
            .ok_or_else(|| AppError::conflict("no prompts are available for that mode"))?;
        let imposters =
            logic::pick_imposters(&mut rng, &player_ids, settings.num_imposters as usize);
        (prompt_id, imposters)
    };

    let deadline = now + timing.seconds(settings.read_seconds);
    sqlx::query(
        "UPDATE imposter_rounds SET phase = ?, mode = ?, prompt_id = ?, deadline = ?, answer_at = NULL
         WHERE id = ?",
    )
    .bind(Phase::Answering)
    .bind(mode)
    .bind(prompt_id)
    .bind(deadline)
    .bind(&round.id)
    .execute(&mut *conn)
    .await?;
    round.phase = Phase::Answering;
    round.mode = Some(mode);
    round.prompt_id = Some(prompt_id);
    round.deadline = Some(deadline);
    round.answer_at = None;

    for player_id in &imposters {
        sqlx::query("INSERT INTO imposter_round_imposters (round_id, player_id) VALUES (?, ?)")
            .bind(&round.id)
            .bind(player_id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

async fn update_round(
    conn: &mut SqliteConnection,
    round: &mut Round,
    phase: Phase,
    deadline: Option<i64>,
    answer_at: Option<i64>,
) -> AppResult<()> {
    sqlx::query("UPDATE imposter_rounds SET phase = ?, deadline = ?, answer_at = ? WHERE id = ?")
        .bind(phase)
        .bind(deadline)
        .bind(answer_at)
        .bind(&round.id)
        .execute(conn)
        .await?;
    round.phase = phase;
    round.deadline = deadline;
    round.answer_at = answer_at;
    Ok(())
}

/// Whether the round is still in the reading part of the answering phase.
fn is_reading(round: &Round) -> bool {
    round.phase == Phase::Answering && round.answer_at.is_none()
}

/// Mark a player as having read their question. Starts the countdown once
/// every player is ready. Being ready twice is fine.
pub async fn mark_ready(
    conn: &mut SqliteConnection,
    game_id: &str,
    player_id: &str,
    timing: &Timing,
    now: i64,
) -> AppResult<(Round, Option<Change>)> {
    let mut round = require_current_round(conn, game_id).await?;
    if !is_reading(&round) {
        return Err(AppError::conflict(format!(
            "round {} isn't in the reading step",
            round.round_number
        )));
    }
    games::fetch_player_in_game(conn, game_id, player_id).await?;

    sqlx::query("INSERT OR IGNORE INTO imposter_ready (round_id, player_id) VALUES (?, ?)")
        .bind(&round.id)
        .bind(player_id)
        .execute(&mut *conn)
        .await?;

    let ready = ready_ids(conn, &round.id).await?.len() as i64;
    if ready >= count_players(conn, game_id).await? {
        start_countdown(conn, &mut round, timing, now).await?;
        return Ok((round, Some(Change::CountdownStarted)));
    }
    Ok((round, None))
}

/// End reading: everyone answers at `answer_at`, and voting opens after
/// they've had a moment to look around.
async fn start_countdown(
    conn: &mut SqliteConnection,
    round: &mut Round,
    timing: &Timing,
    now: i64,
) -> AppResult<()> {
    let answer_at = now + timing.countdown_ms;
    let deadline = answer_at + timing.show_ms;
    update_round(
        conn,
        round,
        Phase::Answering,
        Some(deadline),
        Some(answer_at),
    )
    .await
}

async fn start_voting(
    conn: &mut SqliteConnection,
    round: &mut Round,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<()> {
    let deadline = now + timing.seconds(settings.vote_seconds);
    let answer_at = round.answer_at;
    update_round(conn, round, Phase::Voting, Some(deadline), answer_at).await
}

/// Load the current round for a vote, checking it is open and that both
/// players are in the game and haven't already submitted.
async fn open_ballot(
    conn: &mut SqliteConnection,
    game_id: &str,
    voter_id: &str,
    target_id: &str,
) -> AppResult<Round> {
    let round = require_current_round(conn, game_id).await?;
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
    if own_vote(conn, &round.id, voter_id)
        .await?
        .is_some_and(|v| v.submitted)
    {
        return Err(AppError::conflict("you have already submitted your vote"));
    }
    Ok(round)
}

async fn upsert_vote(
    conn: &mut SqliteConnection,
    round_id: &str,
    voter_id: &str,
    target_id: &str,
    submitted: bool,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO imposter_votes (round_id, voter_id, target_id, submitted) VALUES (?, ?, ?, ?)
         ON CONFLICT (round_id, voter_id)
         DO UPDATE SET target_id = excluded.target_id, submitted = excluded.submitted",
    )
    .bind(round_id)
    .bind(voter_id)
    .bind(target_id)
    .bind(submitted)
    .execute(conn)
    .await?;
    Ok(())
}

/// Select (or change) whom a player will vote for, without submitting.
/// The selection is submitted for them if voting ends first.
pub async fn select_vote(
    conn: &mut SqliteConnection,
    game_id: &str,
    voter_id: &str,
    target_id: &str,
) -> AppResult<Round> {
    let round = open_ballot(conn, game_id, voter_id, target_id).await?;
    upsert_vote(conn, &round.id, voter_id, target_id, false).await?;
    Ok(round)
}

/// Submit a vote, which can't be changed afterwards. Reveals the round
/// once every player has submitted.
pub async fn submit_vote(
    conn: &mut SqliteConnection,
    game_id: &str,
    voter_id: &str,
    target_id: &str,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<(Round, Option<Change>)> {
    let mut round = open_ballot(conn, game_id, voter_id, target_id).await?;
    upsert_vote(conn, &round.id, voter_id, target_id, true).await?;

    if count_votes(conn, &round.id).await? >= count_players(conn, game_id).await? {
        let change = reveal_round(conn, &mut round, settings, timing, now).await?;
        return Ok((round, Some(change)));
    }
    Ok((round, None))
}

/// Reveal the round, submitting any selections that weren't. Finishes the
/// game after the last round; otherwise the next round starts once the
/// results have been up for `results_seconds`.
async fn reveal_round(
    conn: &mut SqliteConnection,
    round: &mut Round,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<Change> {
    sqlx::query("UPDATE imposter_votes SET submitted = 1 WHERE round_id = ?")
        .bind(&round.id)
        .execute(&mut *conn)
        .await?;
    let last = settings.is_last_round(round);
    let next_round_at = (!last).then(|| now + timing.seconds(settings.results_seconds));
    let answer_at = round.answer_at;
    update_round(conn, round, Phase::Revealed, next_round_at, answer_at).await?;
    let game_finished = last && games::finish(conn, &round.game_id).await?;
    Ok(Change::Revealed { game_finished })
}

/// End voting early and reveal the current round.
pub async fn reveal(
    conn: &mut SqliteConnection,
    game_id: &str,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<(Round, Change)> {
    let mut round = require_current_round(conn, game_id).await?;
    if round.phase != Phase::Voting {
        return Err(AppError::conflict(format!(
            "round {} is not in the voting phase",
            round.round_number
        )));
    }
    let change = reveal_round(conn, &mut round, settings, timing, now).await?;
    Ok((round, change))
}

/// Remove a player from the game. Their rows in every round go with them:
/// whether they were an imposter, whether they were ready, the votes they
/// cast and the votes cast for them (those voters can vote again).
///
/// If the current round was only waiting on them, it moves on: a mode is
/// picked at random when they were choosing, the countdown starts when
/// everyone left is ready, and the round is revealed when everyone left has
/// voted. Returns the current round, and what changed if it moved on.
pub async fn remove_player(
    conn: &mut SqliteConnection,
    game_id: &str,
    player_id: &str,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<Option<(Round, Option<Change>)>> {
    sqlx::query("DELETE FROM players WHERE id = ? AND game_id = ?")
        .bind(player_id)
        .bind(game_id)
        .execute(&mut *conn)
        .await?;

    let Some(mut round) = current_round(conn, game_id).await? else {
        return Ok(None);
    };
    let players = count_players(conn, game_id).await?;
    let change = match round.phase {
        // The chooser's row was deleted, so `chooser_id` is now NULL.
        Phase::Choosing
            if round.chooser_id.is_none() && players as usize >= settings.min_players() =>
        {
            let mode = *logic::pick_one(&mut rand::rng(), &settings.modes)
                .ok_or_else(|| AppError::conflict("the game has no modes enabled"))?;
            begin_answering(conn, &mut round, settings, mode, timing, now).await?;
            Some(Change::ModeChosen)
        }
        Phase::Answering
            if is_reading(&round)
                && players > 0
                && ready_ids(conn, &round.id).await?.len() as i64 >= players =>
        {
            start_countdown(conn, &mut round, timing, now).await?;
            Some(Change::CountdownStarted)
        }
        Phase::Voting if players > 0 && count_votes(conn, &round.id).await? >= players => {
            Some(reveal_round(conn, &mut round, settings, timing, now).await?)
        }
        _ => None,
    };
    Ok(Some((round, change)))
}

/// Apply whatever the current round's deadline calls for, if it has passed:
/// pick a mode at random, start the countdown, open voting, reveal, or start the next round.
/// Returns the round that changed (a new one after `RoundStarted`).
pub async fn advance_if_due(
    conn: &mut SqliteConnection,
    game: &Game,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<Option<(Round, Change)>> {
    if game.status == games::GameStatus::Finished {
        return Ok(None);
    }
    let Some(mut round) = current_round(conn, &game.id).await? else {
        return Ok(None);
    };
    // Rounds from before timers existed have no deadline; let them move on.
    let due = round.deadline.is_none_or(|d| d <= now);
    let change = match round.phase {
        _ if !due => return Ok(None),
        Phase::Choosing => {
            let mode = *logic::pick_one(&mut rand::rng(), &settings.modes)
                .ok_or_else(|| AppError::conflict("the game has no modes enabled"))?;
            begin_answering(conn, &mut round, settings, mode, timing, now).await?;
            Change::ModeChosen
        }
        Phase::Answering if round.answer_at.is_none() => {
            start_countdown(conn, &mut round, timing, now).await?;
            Change::CountdownStarted
        }
        Phase::Answering => {
            start_voting(conn, &mut round, settings, timing, now).await?;
            Change::VotingStarted
        }
        Phase::Voting => reveal_round(conn, &mut round, settings, timing, now).await?,
        Phase::Revealed if round.deadline.is_none() || settings.is_last_round(&round) => {
            return Ok(None);
        }
        Phase::Revealed => {
            let next = start_round(conn, game, settings, timing, now).await?;
            return Ok(Some((next, Change::RoundStarted)));
        }
    };
    Ok(Some((round, change)))
}
