//! The built-in prompts, from `data/imposter_prompts.json`.
//!
//! The file is compiled into the binary and loaded into `imposter_prompts`
//! on startup when the table is empty, so a fresh database gets every
//! prompt and an existing one is left alone.

use serde::Deserialize;
use sqlx::SqlitePool;

use super::Mode;

const PROMPTS_JSON: &str = include_str!("../../../data/imposter_prompts.json");

#[derive(Debug, Deserialize)]
struct Prompt {
    question: String,
    #[serde(rename = "type")]
    kind: Kind,
}

/// The file's name for each mode.
#[derive(Debug, Clone, Copy, Deserialize)]
enum Kind {
    Hands,
    Pointing,
    Counting,
    Object,
    Emote,
}

impl From<Kind> for Mode {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Hands => Mode::RaiseHand,
            Kind::Pointing => Mode::Point,
            Kind::Counting => Mode::Fingers,
            Kind::Object => Mode::Object,
            Kind::Emote => Mode::Emote,
        }
    }
}

fn parse() -> Vec<Prompt> {
    serde_json::from_str(PROMPTS_JSON).expect("data/imposter_prompts.json is malformed")
}

/// Load the built-in prompts if `imposter_prompts` is empty.
pub async fn seed(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM imposter_prompts")
        .fetch_one(&mut *tx)
        .await?;
    if count > 0 {
        return Ok(());
    }
    for prompt in parse() {
        sqlx::query("INSERT INTO imposter_prompts (mode, text) VALUES (?, ?)")
            .bind(Mode::from(prompt.kind))
            .bind(prompt.question)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_mode_has_prompts() {
        let modes: HashSet<Mode> = parse().into_iter().map(|p| p.kind.into()).collect();
        for mode in [Mode::RaiseHand, Mode::Point, Mode::Fingers, Mode::Object, Mode::Emote] {
            assert!(modes.contains(&mode), "no prompts for {mode:?}");
        }
    }
}
