//! Models shared by every game type, plus dispatch to type-specific code.
//!
//! Adding a new game type:
//! 1. add a variant to [`GameType`], [`CreateGameRequest`] and [`GameSettings`],
//! 2. add a migration with the type's tables,
//! 3. add a `games/<name>/` module and nest its router in `routes::router`.

pub mod imposter;

use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum GameType {
    Imposter,
}

impl GameType {
    pub fn max_players(self) -> i64 {
        match self {
            Self::Imposter => imposter::MAX_PLAYERS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum GameStatus {
    Lobby,
    InProgress,
    Finished,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Game {
    pub id: String,
    pub game_type: GameType,
    pub status: GameStatus,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Player {
    pub id: String,
    pub game_id: String,
    pub name: String,
    pub created_at: String,
}

/// Body of `POST /api/v1/game`. The `game_type` field selects the variant and
/// the remaining fields are that game's settings, e.g.
/// `{"game_type": "imposter", "num_imposters": 2, "num_rounds": 5}`.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "game_type", rename_all = "snake_case")]
pub enum CreateGameRequest {
    Imposter(imposter::ImposterSettings),
}

impl CreateGameRequest {
    pub fn game_type(&self) -> GameType {
        match self {
            CreateGameRequest::Imposter(_) => GameType::Imposter,
        }
    }
}

/// Type-specific settings, serialized without a tag (the game's `game_type`
/// already says which kind it is).
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum GameSettings {
    Imposter(imposter::ImposterSettings),
}

#[derive(Debug, Clone, Serialize)]
pub struct GameDetail {
    #[serde(flatten)]
    pub game: Game,
    pub max_players: i64,
    pub settings: GameSettings,
    pub players: Vec<Player>,
}

pub async fn fetch_game(conn: &mut SqliteConnection, game_id: &str) -> AppResult<Game> {
    sqlx::query_as::<_, Game>("SELECT id, game_type, status, created_at FROM games WHERE id = ?")
        .bind(game_id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::not_found(format!("game {game_id} not found")))
}

/// Mark a game finished. Returns false if it already was.
pub async fn finish(conn: &mut SqliteConnection, game_id: &str) -> AppResult<bool> {
    let result =
        sqlx::query("UPDATE games SET status = 'finished' WHERE id = ? AND status != 'finished'")
            .bind(game_id)
            .execute(conn)
            .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn list_players(conn: &mut SqliteConnection, game_id: &str) -> AppResult<Vec<Player>> {
    Ok(sqlx::query_as::<_, Player>(
        "SELECT id, game_id, name, created_at FROM players
         WHERE game_id = ? ORDER BY created_at, rowid",
    )
    .bind(game_id)
    .fetch_all(conn)
    .await?)
}

pub async fn fetch_player(conn: &mut SqliteConnection, player_id: &str) -> AppResult<Player> {
    sqlx::query_as::<_, Player>("SELECT id, game_id, name, created_at FROM players WHERE id = ?")
        .bind(player_id)
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| AppError::not_found(format!("player {player_id} not found")))
}

/// Find a player in a game by name. Names are unique within a game.
pub async fn fetch_player_by_name(
    conn: &mut SqliteConnection,
    game_id: &str,
    name: &str,
) -> AppResult<Player> {
    sqlx::query_as::<_, Player>(
        "SELECT id, game_id, name, created_at FROM players WHERE game_id = ? AND name = ?",
    )
    .bind(game_id)
    .bind(name)
    .fetch_optional(conn)
    .await?
    .ok_or_else(|| AppError::not_found(format!("no player named '{name}' in game {game_id}")))
}

/// Fetch a player and check that they belong to `game_id`.
pub async fn fetch_player_in_game(
    conn: &mut SqliteConnection,
    game_id: &str,
    player_id: &str,
) -> AppResult<Player> {
    let player = fetch_player(conn, player_id).await?;
    if player.game_id != game_id {
        return Err(AppError::bad_request(format!(
            "player {player_id} is not in game {game_id}"
        )));
    }
    Ok(player)
}

/// Insert the type-specific settings row for a newly created game.
pub async fn insert_settings(
    conn: &mut SqliteConnection,
    game_id: &str,
    request: &CreateGameRequest,
) -> AppResult<()> {
    match request {
        CreateGameRequest::Imposter(settings) => {
            imposter::insert_settings(conn, game_id, settings).await
        }
    }
}

pub async fn fetch_settings(conn: &mut SqliteConnection, game: &Game) -> AppResult<GameSettings> {
    match game.game_type {
        GameType::Imposter => imposter::fetch_settings(conn, &game.id)
            .await
            .map(GameSettings::Imposter),
    }
}

pub async fn fetch_game_detail(
    conn: &mut SqliteConnection,
    game_id: &str,
) -> AppResult<GameDetail> {
    let game = fetch_game(conn, game_id).await?;
    let settings = fetch_settings(conn, &game).await?;
    let players = list_players(conn, game_id).await?;
    Ok(GameDetail {
        max_players: game.game_type.max_players(),
        game,
        settings,
        players,
    })
}
