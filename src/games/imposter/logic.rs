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
    /// The player who got the most votes, if exactly one did. `None` on a
    /// tie or when nobody voted.
    pub voted_out: Option<String>,
}

/// A player's points so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlayerScore {
    pub player_id: String,
    pub points: i64,
}

/// Points for voting for an imposter, whether or not they're voted out.
pub const CORRECT_GUESS_POINTS: i64 = 1;
/// Points for every innocent player when an imposter is voted out.
pub const VOTED_OUT_POINTS: i64 = 2;
/// Points for each imposter who isn't voted out in a round.
pub const SURVIVAL_POINTS: i64 = 1;

/// What scoring needs to know about one revealed round.
#[derive(Debug, Clone)]
pub struct ScoredRound {
    /// `(voter_id, target_id)` pairs.
    pub votes: Vec<(String, String)>,
    pub imposter_ids: Vec<String>,
    pub voted_out: Option<String>,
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

/// Count votes (`(voter_id, target_id)` pairs) and work out who, if anyone,
/// is voted out. A tie for first place votes nobody out.
pub fn tally_votes(votes: &[(String, String)]) -> Outcome {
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

    let voted_out = match tally.as_slice() {
        [first, second, ..] if first.votes == second.votes => None,
        [first, ..] => Some(first.player_id.clone()),
        [] => None,
    };

    Outcome { tally, voted_out }
}

/// Points each player earns in one round:
///
/// - [`CORRECT_GUESS_POINTS`] to each innocent player who voted for an
///   imposter,
/// - [`VOTED_OUT_POINTS`] to every innocent player in `player_ids` when an
///   imposter is voted out,
/// - [`SURVIVAL_POINTS`] to each imposter who isn't voted out.
///
/// Players who earn nothing are left out.
pub fn score_round(round: &ScoredRound, player_ids: &[String]) -> HashMap<String, i64> {
    let is_imposter = |id: &String| round.imposter_ids.contains(id);
    let mut points: HashMap<String, i64> = HashMap::new();

    for (voter, target) in &round.votes {
        if !is_imposter(voter) && is_imposter(target) {
            *points.entry(voter.clone()).or_default() += CORRECT_GUESS_POINTS;
        }
    }
    let caught = round.voted_out.as_ref().is_some_and(is_imposter);
    if caught {
        for player in player_ids.iter().filter(|id| !is_imposter(id)) {
            *points.entry(player.clone()).or_default() += VOTED_OUT_POINTS;
        }
    }
    for imposter in &round.imposter_ids {
        if round.voted_out.as_ref() != Some(imposter) {
            *points.entry(imposter.clone()).or_default() += SURVIVAL_POINTS;
        }
    }
    points
}

/// Every player's total over `rounds`, most points first (ties keep the
/// order of `player_ids`). Points earned by players no longer in
/// `player_ids` are dropped.
pub fn total_scores(rounds: &[ScoredRound], player_ids: &[String]) -> Vec<PlayerScore> {
    let mut totals: HashMap<String, i64> = HashMap::new();
    for round in rounds {
        for (player, points) in score_round(round, player_ids) {
            *totals.entry(player).or_default() += points;
        }
    }
    let mut scores: Vec<PlayerScore> = player_ids
        .iter()
        .map(|id| PlayerScore {
            player_id: id.clone(),
            points: totals.get(id).copied().unwrap_or(0),
        })
        .collect();
    scores.sort_by_key(|s| std::cmp::Reverse(s.points));
    scores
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
        let outcome = tally_votes(&votes);
        assert_eq!(outcome.voted_out.as_deref(), Some("c"));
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
    fn votes_out_the_single_most_voted_player() {
        let votes = vec![vote("a", "b"), vote("c", "b"), vote("b", "a")];
        let outcome = tally_votes(&votes);
        assert_eq!(outcome.voted_out.as_deref(), Some("b"));
    }

    #[test]
    fn tie_votes_nobody_out() {
        let votes = vec![
            vote("a", "c"),
            vote("b", "d"),
            vote("c", "a"),
            vote("d", "c"),
            vote("e", "d"),
        ];
        let outcome = tally_votes(&votes);
        assert_eq!(outcome.voted_out, None);
    }

    #[test]
    fn no_votes() {
        let outcome = tally_votes(&[]);
        assert!(outcome.tally.is_empty());
        assert_eq!(outcome.voted_out, None);
    }

    fn scored(votes: Vec<(String, String)>, imposters: &[&str]) -> ScoredRound {
        let voted_out = tally_votes(&votes).voted_out;
        ScoredRound {
            votes,
            imposter_ids: ids(imposters),
            voted_out,
        }
    }

    #[test]
    fn correct_guesses_score_even_when_the_imposter_survives() {
        let players = ids(&["a", "b", "c", "d"]);
        // b is voted out; a guessed the imposter c anyway.
        let round = scored(
            vec![
                vote("a", "c"),
                vote("b", "d"),
                vote("c", "b"),
                vote("d", "b"),
            ],
            &["c"],
        );
        let points = score_round(&round, &players);
        assert_eq!(points.get("a"), Some(&CORRECT_GUESS_POINTS));
        assert_eq!(points.get("b"), None);
        assert_eq!(points.get("d"), None);
        assert_eq!(points.get("c"), Some(&SURVIVAL_POINTS));
    }

    #[test]
    fn voting_out_the_imposter_scores_every_innocent() {
        let players = ids(&["a", "b", "c", "d"]);
        let round = scored(
            vec![
                vote("a", "c"),
                vote("b", "c"),
                vote("c", "a"),
                vote("d", "a"),
            ],
            &["c"],
        );
        // A tie between a and c: nobody is voted out.
        assert_eq!(round.voted_out, None);

        let round = scored(
            vec![
                vote("a", "c"),
                vote("b", "c"),
                vote("c", "a"),
                vote("d", "b"),
            ],
            &["c"],
        );
        let points = score_round(&round, &players);
        assert_eq!(points["a"], CORRECT_GUESS_POINTS + VOTED_OUT_POINTS);
        assert_eq!(points["b"], CORRECT_GUESS_POINTS + VOTED_OUT_POINTS);
        assert_eq!(points["d"], VOTED_OUT_POINTS);
        assert_eq!(points.get("c"), None, "a caught imposter scores nothing");
    }

    #[test]
    fn imposters_get_no_guess_points_for_each_other() {
        let players = ids(&["a", "b", "c", "d", "e"]);
        let round = scored(vec![vote("c", "d"), vote("a", "b")], &["c", "d"]);
        let points = score_round(&round, &players);
        assert_eq!(points["c"], SURVIVAL_POINTS);
        assert_eq!(points["d"], SURVIVAL_POINTS);
    }

    #[test]
    fn totals_add_up_rounds_and_include_everyone() {
        let players = ids(&["a", "b", "c", "d"]);
        let rounds = vec![
            // c survives, a guessed right.
            scored(
                vec![
                    vote("a", "c"),
                    vote("b", "d"),
                    vote("d", "b"),
                    vote("c", "b"),
                ],
                &["c"],
            ),
            // c is voted out.
            scored(
                vec![
                    vote("a", "c"),
                    vote("b", "c"),
                    vote("d", "c"),
                    vote("c", "a"),
                ],
                &["c"],
            ),
        ];
        let totals = total_scores(&rounds, &players);
        let get = |id: &str| totals.iter().find(|s| s.player_id == id).unwrap().points;
        assert_eq!(get("a"), 1 + 1 + 2);
        assert_eq!(get("b"), 1 + 2);
        assert_eq!(get("d"), 1 + 2);
        assert_eq!(get("c"), 1);
        assert_eq!(totals[0].player_id, "a");
        assert_eq!(totals.len(), 4);
        assert!(total_scores(&[], &players).iter().all(|s| s.points == 0));
    }
}
