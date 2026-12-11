//! The built-in prompts, from `data/imposter_prompts.json`.
//!
//! The file is compiled into the binary and loaded into `imposter_prompts`
//! on startup for every mode that has no prompts yet. A fresh database gets
//! every prompt, an existing one gets prompts for newly added modes, and
//! modes that already have prompts are left alone.

use serde::Deserialize;
use sqlx::SqlitePool;

use super::Mode;

const PROMPTS_JSON: &str = include_str!("../../../data/imposter_prompts.json");

#[derive(Debug, Deserialize)]
struct Prompt {
    question: String,
    /// What imposters are asked instead. Only written prompts have one.
    #[serde(default)]
    imposter_question: Option<String>,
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
    Written,
}

impl From<Kind> for Mode {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Hands => Mode::RaiseHand,
            Kind::Pointing => Mode::Point,
            Kind::Counting => Mode::Fingers,
            Kind::Object => Mode::Object,
            Kind::Emote => Mode::Emote,
            Kind::Written => Mode::Written,
        }
    }
}

fn parse() -> Vec<Prompt> {
    serde_json::from_str(PROMPTS_JSON).expect("data/imposter_prompts.json is malformed")
}

/// Load the built-in prompts of every mode that has none yet.
pub async fn seed(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let seeded: Vec<Mode> = sqlx::query_scalar("SELECT DISTINCT mode FROM imposter_prompts")
        .fetch_all(&mut *tx)
        .await?;
    for prompt in parse() {
        let mode = Mode::from(prompt.kind);
        if seeded.contains(&mode) {
            continue;
        }
        sqlx::query("INSERT INTO imposter_prompts (mode, text, imposter_text) VALUES (?, ?, ?)")
            .bind(mode)
            .bind(prompt.question)
            .bind(prompt.imposter_question)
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
        for mode in [
            Mode::RaiseHand,
            Mode::Point,
            Mode::Fingers,
            Mode::Object,
            Mode::Emote,
            Mode::Written,
        ] {
            assert!(modes.contains(&mode), "no prompts for {mode:?}");
        }
    }

    #[test]
    fn written_prompts_and_only_they_have_an_imposter_question() {
        for prompt in parse() {
            let written = matches!(prompt.kind, Kind::Written);
            assert_eq!(
                written,
                prompt.imposter_question.is_some(),
                "{:?}: {}",
                prompt.kind,
                prompt.question
            );
        }
    }
}
