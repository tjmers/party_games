//! Pure game logic for the imposter game, kept free of I/O so it is easy to test.

use std::collections::HashMap;

use rand::{Rng, seq::IndexedRandom};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VoteTally {
    pub player_id: String,
    pub votes: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Players who received votes, most votes first (ties broken by id).
    pub tally: Vec<VoteTally>,
    /// Everyone tied for the most votes. Empty when nobody voted.
    pub most_voted: Vec<String>,
    /// True when a single player got the most votes and is an imposter.
    pub imposters_caught: bool,
}

/// Pick `count` distinct players at random to be imposters.
///
/// Panics if `count > players.len()`; callers validate player count first.
pub fn pick_imposters<R: Rng + ?Sized>(
    rng: &mut R,
    players: &[String],
    count: usize,
) -> Vec<String> {
    assert!(count <= players.len(), "more imposters than players");
    players.sample(rng, count).cloned().collect()
}

/// Pick one item at random. Returns `None` for an empty slice.
pub fn pick_one<'a, R: Rng + ?Sized, T>(rng: &mut R, items: &'a [T]) -> Option<&'a T> {
    items.choose(rng)
}

/// Pick who chooses the next round's mode from `(player_id, times_chosen)`
/// pairs: a random player among those who have chosen the fewest times, so
/// nobody chooses twice before everyone has chosen once. Returns `None` for
/// an empty slice.
pub fn pick_chooser<'a, R: Rng + ?Sized>(
    rng: &mut R,
    counts: &'a [(String, i64)],
) -> Option<&'a String> {
    let fewest = counts.iter().map(|(_, n)| *n).min()?;
    let candidates: Vec<&String> = counts
        .iter()
        .filter(|(_, n)| *n == fewest)
        .map(|(id, _)| id)
        .collect();
    candidates.choose(rng).copied()
}

/// Count votes (`(voter_id, target_id)` pairs) and decide whether the group
/// caught an imposter. A tie for first place counts as not caught.
pub fn tally_votes(votes: &[(String, String)], imposter_ids: &[String]) -> Outcome {
    let mut counts: HashMap<&str, i64> = HashMap::new();
    for (_, target) in votes {
        *counts.entry(target.as_str()).or_default() += 1;
    }

    let mut tally: Vec<VoteTally> = counts
        .into_iter()
        .map(|(player_id, votes)| VoteTally {
            player_id: player_id.to_string(),
            votes,
        })
        .collect();
    tally.sort_by(|a, b| {
        b.votes
            .cmp(&a.votes)
            .then_with(|| a.player_id.cmp(&b.player_id))
    });

    let top = tally.first().map_or(0, |t| t.votes);
    let most_voted: Vec<String> = tally
        .iter()
        .take_while(|t| t.votes == top && top > 0)
        .map(|t| t.player_id.clone())
        .collect();

    let imposters_caught = most_voted.len() == 1 && imposter_ids.contains(&most_voted[0]);

    Outcome {
        tally,
        most_voted,
        imposters_caught,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn vote(voter: &str, target: &str) -> (String, String) {
        (voter.to_string(), target.to_string())
    }

    #[test]
    fn picks_distinct_imposters() {
        let players = ids(&["a", "b", "c", "d", "e"]);
        let mut rng = rand::rng();
        for _ in 0..100 {
            let mut picked = pick_imposters(&mut rng, &players, 2);
            assert_eq!(picked.len(), 2);
            picked.sort();
            picked.dedup();
            assert_eq!(picked.len(), 2, "imposters must be distinct");
            assert!(picked.iter().all(|p| players.contains(p)));
        }
    }

    #[test]
    fn chooser_is_drawn_without_replacement() {
        let mut rng = rand::rng();
        for _ in 0..50 {
            let mut counts: Vec<(String, i64)> = ["a", "b", "c", "d"]
                .iter()
                .map(|id| (id.to_string(), 0))
                .collect();
            let mut picked = Vec::new();
            for _ in 0..counts.len() {
                let chooser = pick_chooser(&mut rng, &counts).unwrap().clone();
                counts.iter_mut().find(|(id, _)| *id == chooser).unwrap().1 += 1;
                picked.push(chooser);
            }
            picked.sort();
            assert_eq!(
                picked,
                ids(&["a", "b", "c", "d"]),
                "everyone picks once per cycle"
            );
        }
    }

    #[test]
    fn chooser_prefers_players_who_have_chosen_least() {
        let counts = vec![
            ("a".to_string(), 2),
            ("b".to_string(), 1),
            ("c".to_string(), 2),
        ];
        let mut rng = rand::rng();
        for _ in 0..20 {
            assert_eq!(pick_chooser(&mut rng, &counts).unwrap(), "b");
        }
        assert!(pick_chooser(&mut rng, &[]).is_none());
    }

    #[test]
    fn catches_single_top_voted_imposter() {
        let votes = vec![
            vote("a", "c"),
            vote("b", "c"),
            vote("c", "a"),
            vote("d", "c"),
        ];
        let outcome = tally_votes(&votes, &ids(&["c"]));
        assert_eq!(outcome.most_voted, ids(&["c"]));
        assert!(outcome.imposters_caught);
        assert_eq!(
            outcome.tally[0],
            VoteTally {
                player_id: "c".into(),
                votes: 3
            }
        );
        assert_eq!(
            outcome.tally[1],
            VoteTally {
                player_id: "a".into(),
                votes: 1
            }
        );
    }

    #[test]
    fn wrong_accusation_is_not_caught() {
        let votes = vec![vote("a", "b"), vote("c", "b"), vote("b", "a")];
        let outcome = tally_votes(&votes, &ids(&["c"]));
        assert_eq!(outcome.most_voted, ids(&["b"]));
        assert!(!outcome.imposters_caught);
    }

    #[test]
    fn tie_is_not_caught() {
        let votes = vec![
            vote("a", "c"),
            vote("b", "d"),
            vote("c", "a"),
            vote("d", "c"),
            vote("e", "d"),
        ];
        let outcome = tally_votes(&votes, &ids(&["c"]));
        assert_eq!(outcome.most_voted, ids(&["c", "d"]));
        assert!(!outcome.imposters_caught);
    }

    #[test]
    fn no_votes() {
        let outcome = tally_votes(&[], &ids(&["c"]));
        assert!(outcome.tally.is_empty());
        assert!(outcome.most_voted.is_empty());
        assert!(!outcome.imposters_caught);
    }
}
