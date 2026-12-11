//! The "imposter" game.
//!
//! The game is played in `num_sets` sets. Each set is up to
//! [`ROUNDS_PER_SET`] rounds in one [`Mode`], and `num_imposters` players
//! are secretly the imposters for the whole set. Each round everyone else is
//! shown the same prompt. Players answer in person, in the way the mode says
//! (raising a hand, pointing at someone, holding up fingers, grabbing an
//! object or acting it out), then vote on who they think an imposter is.
//! Voting an imposter out ends the set early. The last set is always
//! [`Mode::Written`]: players type an answer, and the imposters get a
//! similar but different prompt.
//!
//! A round moves through `choosing` -> `answering` -> `voting` -> `revealed`,
//! driven by timers set when the game is created:
//!
//! - `choosing`: only in the first round of a set, and not in the last set.
//!   A player picks the set's mode from the game's enabled modes that
//!   haven't been played yet. Choosers are drawn at random without
//!   replacement: nobody picks twice until everyone has picked once. If
//!   `choose_seconds` runs out, a mode is picked at random. Games with a
//!   single mode skip this phase.
//! - `answering`: players read their question and press ready (in written
//!   rounds, submit their answer). Once all are ready, or `read_seconds`
//!   (`write_seconds`) runs out, a countdown starts that ends at
//!   `answer_at`, when everyone answers at once. Voting opens
//!   [`Timing::show_ms`] later. Written rounds skip the countdown and go
//!   straight to voting.
//! - `voting`: the innocents' prompt is shown, along with the answers in
//!   written rounds. Players select someone and submit. Once all have
//!   submitted, or `vote_seconds` runs out, the round is revealed.
//!   Selections that were never submitted count as votes.
//! - `revealed`: the player voted out, and whether they were an imposter.
//!   The imposters and everyone's points are only revealed once the set
//!   ends. The results stay up for `results_seconds`, then the next round
//!   starts.
//!
//! The game finishes when the last set ends. [`timers`] fires the
//! deadlines.

pub mod logic;
pub mod prompts;
pub mod routes;
pub mod timers;

use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use self::logic::{PlayerScore, ScoredRound, VoteTally};
use crate::{
    error::{AppError, AppResult},
    games::{self, Game},
};

pub const MAX_IMPOSTERS: u32 = 10;
pub const MAX_PLAYERS: i64 = 32;
pub const MAX_SETS: u32 = 10;
/// The most rounds a set has. Voting an imposter out ends it sooner.
pub const ROUNDS_PER_SET: i64 = 3;
/// The longest answer allowed in a written round, in characters.
pub const MAX_ANSWER_CHARS: usize = 200;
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
    /// Type an answer. Always the last set's mode, and never one a game
    /// enables.
    Written,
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
    /// How many sets the game has. The last is always written.
    #[serde(default = "default_num_sets")]
    pub num_sets: u32,
    /// The modes sets other than the last can be played in. Left out or
    /// empty when creating a game, the modes enabled by default.
    #[serde(default)]
    #[sqlx(skip)]
    pub modes: Vec<Mode>,
    /// How long the chooser gets to pick the round's mode.
    #[serde(default = "default_choose_seconds")]
    pub choose_seconds: u32,
    /// How long players get to read their question before the countdown.
    #[serde(default = "default_read_seconds")]
    pub read_seconds: u32,
    /// How long players get to write their answer in written rounds.
    #[serde(default = "default_write_seconds")]
    pub write_seconds: u32,
    /// How long voting stays open.
    #[serde(default = "default_vote_seconds")]
    pub vote_seconds: u32,
    /// How long the results stay up before the next round starts.
    #[serde(default = "default_results_seconds")]
    pub results_seconds: u32,
}

fn default_num_sets() -> u32 {
    4
}

fn default_write_seconds() -> u32 {
    60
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
        if !(1..=MAX_SETS).contains(&self.num_sets) {
            return Err(AppError::bad_request(format!(
                "num_sets must be between 1 and {MAX_SETS}"
            )));
        }
        if self.modes.is_empty() {
            return Err(AppError::bad_request("at least one mode must be enabled"));
        }
        if self.modes.contains(&Mode::Written) {
            return Err(AppError::bad_request(
                "the written mode is always the last set and can't be enabled",
            ));
        }
        for (name, value) in [
            ("choose_seconds", self.choose_seconds),
            ("read_seconds", self.read_seconds),
            ("write_seconds", self.write_seconds),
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

    /// Whether `round` is the game's final round: it ended the last set.
    pub fn is_last_round(&self, round: &Round) -> bool {
        round.ends_set && round.set_number >= i64::from(self.num_sets)
    }

    /// Whether `set_number` is the written final.
    pub fn is_last_set(&self, set_number: i64) -> bool {
        set_number >= i64::from(self.num_sets)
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
    /// Which set the round belongs to, from 1.
    pub set_number: i64,
    /// The round's place in its set, from 1 to [`ROUNDS_PER_SET`].
    pub round_in_set: i64,
    /// Set once the round is revealed, if it ends its set: an imposter was
    /// voted out, or it was the set's last round.
    pub ends_set: bool,
    /// Who picks the mode. `None` except in the first round of a set in a
    /// game with more than one mode.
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

/// What one player is told for a round. `prompt` is `None` for imposters,
/// except in written rounds, where they get a different prompt.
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

/// An answer typed in a written round.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Answer {
    pub player_id: String,
    pub text: String,
}

/// A player's own vote in the current round.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct OwnVote {
    pub target_id: String,
    /// False while it is only a selection.
    pub submitted: bool,
}

/// Everything revealed at the end of a round. Who the imposters are, and
/// everyone's points, only once the set has ended: anything sooner would
/// give the imposters away.
#[derive(Debug, Clone, Serialize)]
pub struct RoundResult {
    pub round_number: i64,
    pub set_number: i64,
    pub round_in_set: i64,
    pub mode: Mode,
    /// The innocents' prompt.
    pub prompt: String,
    pub votes: Vec<Vote>,
    pub tally: Vec<VoteTally>,
    /// The player with the most votes, if exactly one had the most.
    pub voted_out: Option<String>,
    pub voted_out_was_imposter: bool,
    /// Whether this round ended its set.
    pub ends_set: bool,
    /// The set's imposters. Empty unless `ends_set`.
    pub imposter_ids: Vec<String>,
    /// Every player's points over all the sets played so far, most first.
    /// `None` unless `ends_set`.
    pub scores: Option<Vec<PlayerScore>>,
}

/// The state of a round as seen by a client. `assignment` and `own_vote`
/// are only present when a `player_id` was supplied (and `assignment` only
/// once the mode is chosen); `result` only once the round is revealed.
#[derive(Debug, Clone, Serialize)]
pub struct RoundView {
    pub round_number: i64,
    pub phase: Phase,
    pub set_number: i64,
    pub round_in_set: i64,
    pub chooser_id: Option<String>,
    /// The modes the chooser can pick from. Empty unless choosing.
    pub choices: Vec<Mode>,
    pub mode: Option<Mode>,
    /// The innocents' prompt, once voting has opened.
    pub prompt: Option<String>,
    /// Written rounds' answers, once voting has opened.
    pub answers: Vec<Answer>,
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
             (game_id, num_imposters, num_sets, choose_seconds, read_seconds, write_seconds,
              vote_seconds, results_seconds)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(game_id)
    .bind(settings.num_imposters)
    .bind(settings.num_sets)
    .bind(settings.choose_seconds)
    .bind(settings.read_seconds)
    .bind(settings.write_seconds)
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

/// Every mode a game can enable, in display order. Leaves out the written
/// mode, which only the last set uses.
pub async fn list_modes(conn: &mut SqliteConnection) -> AppResult<Vec<ModeInfo>> {
    Ok(sqlx::query_as::<_, ModeInfo>(
        "SELECT id, name, enabled_by_default FROM imposter_modes
         WHERE id != 'written' ORDER BY sort_order",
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
        "SELECT num_imposters, num_sets, choose_seconds, read_seconds, write_seconds,
                vote_seconds, results_seconds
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

/// `SELECT`s every [`Round`] column from `imposter_rounds`, followed by
/// `$rest` (a `WHERE` clause and so on), as a static string.
macro_rules! select_rounds {
    ($rest:literal) => {
        concat!(
            "SELECT id, game_id, round_number, phase, set_number, round_in_set, ends_set,
                    chooser_id, mode, prompt_id, deadline, answer_at
             FROM imposter_rounds ",
            $rest
        )
    };
}

/// The latest round of a game, whatever its phase.
pub async fn current_round(conn: &mut SqliteConnection, game_id: &str) -> AppResult<Option<Round>> {
    Ok(sqlx::query_as::<_, Round>(select_rounds!(
        "WHERE game_id = ? ORDER BY round_number DESC LIMIT 1"
    ))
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
    sqlx::query_as::<_, Round>(select_rounds!("WHERE game_id = ? AND round_number = ?"))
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

/// The round's prompt: the innocents' text, and the imposters' text in
/// written rounds.
async fn prompt_texts(
    conn: &mut SqliteConnection,
    round: &Round,
) -> AppResult<(String, Option<String>)> {
    let prompt_id = round.prompt_id.ok_or_else(|| {
        AppError::conflict(format!("round {} has no prompt yet", round.round_number))
    })?;
    Ok(
        sqlx::query_as("SELECT text, imposter_text FROM imposter_prompts WHERE id = ?")
            .bind(prompt_id)
            .fetch_one(conn)
            .await?,
    )
}

async fn prompt_text(conn: &mut SqliteConnection, round: &Round) -> AppResult<String> {
    Ok(prompt_texts(conn, round).await?.0)
}

/// The answers typed in a written round, in join order.
async fn answers(conn: &mut SqliteConnection, round_id: &str) -> AppResult<Vec<Answer>> {
    Ok(sqlx::query_as::<_, Answer>(
        "SELECT a.player_id, a.text FROM imposter_answers a
         JOIN players p ON p.id = a.player_id
         WHERE a.round_id = ? ORDER BY p.created_at, p.rowid",
    )
    .bind(round_id)
    .fetch_all(conn)
    .await?)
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
    let (text, imposter_text) = prompt_texts(conn, round).await?;
    let prompt = match (is_imposter, round.mode) {
        (false, _) => Some(text),
        (true, Some(Mode::Written)) => imposter_text,
        (true, _) => None,
    };
    Ok(Assignment {
        player_id: player_id.to_string(),
        is_imposter,
        prompt,
    })
}

async fn votes(conn: &mut SqliteConnection, round_id: &str) -> AppResult<Vec<Vote>> {
    Ok(sqlx::query_as::<_, Vote>(
        "SELECT voter_id, target_id FROM imposter_votes WHERE round_id = ? ORDER BY voter_id",
    )
    .bind(round_id)
    .fetch_all(conn)
    .await?)
}

fn vote_pairs(votes: &[Vote]) -> Vec<(String, String)> {
    votes
        .iter()
        .map(|v| (v.voter_id.clone(), v.target_id.clone()))
        .collect()
}

/// What scoring needs to know about a round.
async fn scored_round(conn: &mut SqliteConnection, round_id: &str) -> AppResult<ScoredRound> {
    let votes = vote_pairs(&votes(conn, round_id).await?);
    let voted_out = logic::tally_votes(&votes).voted_out;
    Ok(ScoredRound {
        votes,
        imposter_ids: imposter_ids(conn, round_id).await?,
        voted_out,
    })
}

/// Every player's points over the revealed rounds of sets 1 to
/// `through_set`.
async fn scores(
    conn: &mut SqliteConnection,
    game_id: &str,
    through_set: i64,
) -> AppResult<Vec<PlayerScore>> {
    let round_ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM imposter_rounds
         WHERE game_id = ? AND phase = 'revealed' AND set_number <= ?
         ORDER BY round_number",
    )
    .bind(game_id)
    .bind(through_set)
    .fetch_all(&mut *conn)
    .await?;
    let mut rounds = Vec::with_capacity(round_ids.len());
    for round_id in &round_ids {
        rounds.push(scored_round(conn, round_id).await?);
    }
    let player_ids: Vec<String> = games::list_players(conn, game_id)
        .await?
        .into_iter()
        .map(|p| p.id)
        .collect();
    Ok(logic::total_scores(&rounds, &player_ids))
}

pub async fn round_result(conn: &mut SqliteConnection, round: &Round) -> AppResult<RoundResult> {
    let prompt = prompt_text(conn, round).await?;
    let mode = round.mode.ok_or_else(|| {
        AppError::conflict(format!("round {} has no mode yet", round.round_number))
    })?;
    let imposters = imposter_ids(conn, &round.id).await?;
    let votes = votes(conn, &round.id).await?;
    let outcome = logic::tally_votes(&vote_pairs(&votes));
    let voted_out_was_imposter = outcome
        .voted_out
        .as_ref()
        .is_some_and(|id| imposters.contains(id));
    let scores = match round.ends_set {
        true => Some(scores(conn, &round.game_id, round.set_number).await?),
        false => None,
    };

    Ok(RoundResult {
        round_number: round.round_number,
        set_number: round.set_number,
        round_in_set: round.round_in_set,
        mode,
        prompt,
        votes,
        tally: outcome.tally,
        voted_out: outcome.voted_out,
        voted_out_was_imposter,
        ends_set: round.ends_set,
        imposter_ids: if round.ends_set {
            imposters
        } else {
            Vec::new()
        },
        scores,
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
    let choices = match round.phase {
        Phase::Choosing => {
            let settings = fetch_settings(conn, &round.game_id).await?;
            choices(conn, &round.game_id, &settings).await?
        }
        _ => Vec::new(),
    };
    let voting_open = matches!(round.phase, Phase::Voting | Phase::Revealed);
    let prompt = match voting_open {
        true => Some(prompt_text(conn, round).await?),
        false => None,
    };
    let answers = match voting_open && round.mode == Some(Mode::Written) {
        true => answers(conn, &round.id).await?,
        false => Vec::new(),
    };
    Ok(RoundView {
        round_number: round.round_number,
        phase: round.phase,
        set_number: round.set_number,
        round_in_set: round.round_in_set,
        chooser_id: round.chooser_id.clone(),
        choices,
        mode: round.mode,
        prompt,
        answers,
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

/// Start the next round. It continues the current set (same mode and
/// imposters) unless that set has ended. A new set's mode is the written
/// mode in the last set. Otherwise, with more than one mode a chooser is
/// drawn and the round waits for them to pick, and with one it goes
/// straight to answering in that mode.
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
            "all {} sets have been played",
            settings.num_sets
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

    // Where the round falls, and its mode if nobody has to pick it.
    let (set_number, round_in_set, mode) = match &previous {
        Some(prev) if !prev.ends_set => (prev.set_number, prev.round_in_set + 1, prev.mode),
        _ => {
            let set_number = previous.as_ref().map_or(1, |r| r.set_number + 1);
            let mode = if settings.is_last_set(set_number) {
                Some(Mode::Written)
            } else if settings.has_choice() {
                None
            } else {
                Some(
                    *settings
                        .modes
                        .first()
                        .ok_or_else(|| AppError::conflict("the game has no modes enabled"))?,
                )
            };
            (set_number, 1, mode)
        }
    };
    let chooser_id = match mode {
        None => {
            let counts = chooser_counts(conn, &game.id).await?;
            logic::pick_chooser(&mut rand::rng(), &counts).cloned()
        }
        Some(_) => None,
    };

    let mut round = Round {
        id: uuid::Uuid::new_v4().to_string(),
        game_id: game.id.clone(),
        round_number: previous.as_ref().map_or(1, |r| r.round_number + 1),
        phase: Phase::Choosing,
        set_number,
        round_in_set,
        ends_set: false,
        chooser_id,
        mode: None,
        prompt_id: None,
        deadline: Some(now + timing.seconds(settings.choose_seconds)),
        answer_at: None,
    };
    sqlx::query(
        "INSERT INTO imposter_rounds
             (id, game_id, round_number, phase, set_number, round_in_set, chooser_id, deadline)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&round.id)
    .bind(&round.game_id)
    .bind(round.round_number)
    .bind(round.phase)
    .bind(round.set_number)
    .bind(round.round_in_set)
    .bind(&round.chooser_id)
    .bind(round.deadline)
    .execute(&mut *conn)
    .await?;

    sqlx::query("UPDATE games SET status = 'in_progress' WHERE id = ? AND status = 'lobby'")
        .bind(&game.id)
        .execute(&mut *conn)
        .await?;

    if let Some(mode) = mode {
        begin_answering(conn, &mut round, settings, mode, timing, now).await?;
    }
    Ok(round)
}

/// The modes a chooser can pick from: the game's enabled modes that no set
/// has used yet, or all of them once every one has been played.
pub async fn choices(
    conn: &mut SqliteConnection,
    game_id: &str,
    settings: &ImposterSettings,
) -> AppResult<Vec<Mode>> {
    let played: Vec<Mode> = sqlx::query_scalar(
        "SELECT DISTINCT mode FROM imposter_rounds WHERE game_id = ? AND mode IS NOT NULL",
    )
    .bind(game_id)
    .fetch_all(conn)
    .await?;
    let unplayed: Vec<Mode> = settings
        .modes
        .iter()
        .copied()
        .filter(|m| !played.contains(m))
        .collect();
    Ok(if unplayed.is_empty() {
        settings.modes.clone()
    } else {
        unplayed
    })
}

/// Pick a mode for the round at random from [`choices`], when the chooser
/// ran out of time or left.
async fn choose_at_random(
    conn: &mut SqliteConnection,
    round: &mut Round,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<()> {
    let choices = choices(conn, &round.game_id, settings).await?;
    let mode = *logic::pick_one(&mut rand::rng(), &choices)
        .ok_or_else(|| AppError::conflict("the game has no modes enabled"))?;
    begin_answering(conn, round, settings, mode, timing, now).await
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
    if !choices(conn, game_id, settings).await?.contains(&mode) {
        return Err(AppError::bad_request("that mode has already been played"));
    }
    begin_answering(conn, &mut round, settings, mode, timing, now).await?;
    Ok((round, Change::ModeChosen))
}

/// Set the round's mode, pick a prompt in that mode and the imposters, and
/// start the reading (or writing) timer. Later rounds of a set keep the
/// set's imposters, unless they have all been kicked.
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

    let set_imposters: Vec<String> = sqlx::query_scalar(
        "SELECT ri.player_id FROM imposter_round_imposters ri
         JOIN imposter_rounds r ON r.id = ri.round_id
         WHERE r.game_id = ? AND r.set_number = ? AND r.round_number = ?",
    )
    .bind(&round.game_id)
    .bind(round.set_number)
    .bind(round.round_number - 1)
    .fetch_all(&mut *conn)
    .await?;

    let (prompt_id, imposters) = {
        let mut rng = rand::rng();
        let prompt_id = *logic::pick_one(&mut rng, &prompt_ids)
            .ok_or_else(|| AppError::conflict("no prompts are available for that mode"))?;
        let imposters = if round.round_in_set > 1 && !set_imposters.is_empty() {
            set_imposters
        } else {
            logic::pick_imposters(&mut rng, &player_ids, settings.num_imposters as usize)
        };
        (prompt_id, imposters)
    };

    let seconds = match mode {
        Mode::Written => settings.write_seconds,
        _ => settings.read_seconds,
    };
    let deadline = now + timing.seconds(seconds);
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

/// The current round, checked to be in its reading step.
async fn reading_round(conn: &mut SqliteConnection, game_id: &str) -> AppResult<Round> {
    let round = require_current_round(conn, game_id).await?;
    if !is_reading(&round) {
        return Err(AppError::conflict(format!(
            "round {} isn't in the reading step",
            round.round_number
        )));
    }
    Ok(round)
}

/// Mark a player as ready, and end reading once every player is.
async fn ready_up(
    conn: &mut SqliteConnection,
    round: &mut Round,
    player_id: &str,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<Option<Change>> {
    sqlx::query("INSERT OR IGNORE INTO imposter_ready (round_id, player_id) VALUES (?, ?)")
        .bind(&round.id)
        .bind(player_id)
        .execute(&mut *conn)
        .await?;

    let ready = ready_ids(conn, &round.id).await?.len() as i64;
    if ready >= count_players(conn, &round.game_id).await? {
        return Ok(Some(
            finish_reading(conn, round, settings, timing, now).await?,
        ));
    }
    Ok(None)
}

/// Mark a player as having read their question. Starts the countdown once
/// every player is ready. Being ready twice is fine. Written rounds take an
/// answer instead: see [`submit_answer`].
pub async fn mark_ready(
    conn: &mut SqliteConnection,
    game_id: &str,
    player_id: &str,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<(Round, Option<Change>)> {
    let mut round = reading_round(conn, game_id).await?;
    if round.mode == Some(Mode::Written) {
        return Err(AppError::conflict(
            "this is a written round: submit an answer instead",
        ));
    }
    games::fetch_player_in_game(conn, game_id, player_id).await?;
    let change = ready_up(conn, &mut round, player_id, settings, timing, now).await?;
    Ok((round, change))
}

/// Save a player's answer in a written round, which also marks them ready.
/// They can change it until writing ends. Voting opens once everyone has
/// answered.
pub async fn submit_answer(
    conn: &mut SqliteConnection,
    game_id: &str,
    player_id: &str,
    text: &str,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<(Round, Option<Change>)> {
    let mut round = reading_round(conn, game_id).await?;
    if round.mode != Some(Mode::Written) {
        return Err(AppError::conflict(
            "answers can only be written in written rounds",
        ));
    }
    games::fetch_player_in_game(conn, game_id, player_id).await?;
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_ANSWER_CHARS {
        return Err(AppError::bad_request(format!(
            "an answer must be between 1 and {MAX_ANSWER_CHARS} characters"
        )));
    }
    sqlx::query(
        "INSERT INTO imposter_answers (round_id, player_id, text) VALUES (?, ?, ?)
         ON CONFLICT (round_id, player_id) DO UPDATE SET text = excluded.text",
    )
    .bind(&round.id)
    .bind(player_id)
    .bind(text)
    .execute(&mut *conn)
    .await?;
    let change = ready_up(conn, &mut round, player_id, settings, timing, now).await?;
    Ok((round, change))
}

/// End reading: start the countdown, or in a written round, where there's
/// nothing to show at once, open voting.
async fn finish_reading(
    conn: &mut SqliteConnection,
    round: &mut Round,
    settings: &ImposterSettings,
    timing: &Timing,
    now: i64,
) -> AppResult<Change> {
    if round.mode == Some(Mode::Written) {
        start_voting(conn, round, settings, timing, now).await?;
        Ok(Change::VotingStarted)
    } else {
        start_countdown(conn, round, timing, now).await?;
        Ok(Change::CountdownStarted)
    }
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

/// Reveal the round, submitting any selections that weren't. The round ends
/// its set if an imposter was voted out or it was the set's last round.
/// Finishes the game after the last set; otherwise the next round starts
/// once the results have been up for `results_seconds`.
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
    let outcome = scored_round(conn, &round.id).await?;
    let caught = outcome
        .voted_out
        .as_ref()
        .is_some_and(|id| outcome.imposter_ids.contains(id));
    let ends_set = caught || round.round_in_set >= ROUNDS_PER_SET;
    sqlx::query("UPDATE imposter_rounds SET ends_set = ? WHERE id = ?")
        .bind(ends_set)
        .bind(&round.id)
        .execute(&mut *conn)
        .await?;
    round.ends_set = ends_set;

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
/// picked at random when they were choosing, reading ends when everyone
/// left is ready, and the round is revealed when everyone left has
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
            choose_at_random(conn, &mut round, settings, timing, now).await?;
            Some(Change::ModeChosen)
        }
        Phase::Answering
            if is_reading(&round)
                && players > 0
                && ready_ids(conn, &round.id).await?.len() as i64 >= players =>
        {
            Some(finish_reading(conn, &mut round, settings, timing, now).await?)
        }
        Phase::Voting if players > 0 && count_votes(conn, &round.id).await? >= players => {
            Some(reveal_round(conn, &mut round, settings, timing, now).await?)
        }
        _ => None,
    };
    Ok(Some((round, change)))
}

/// Apply whatever the current round's deadline calls for, if it has passed:
/// pick a mode at random, end reading, open voting, reveal, or start the next round.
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
            choose_at_random(conn, &mut round, settings, timing, now).await?;
            Change::ModeChosen
        }
        Phase::Answering if round.answer_at.is_none() => {
            finish_reading(conn, &mut round, settings, timing, now).await?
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
