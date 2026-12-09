-- Rounds now run on timers set when the game is created.
--
-- Reading the question ends when every player is ready or `read_seconds`
-- runs out, then a synced countdown tells everyone when to answer. Voting
-- ends when everyone has submitted or `vote_seconds` runs out. The results
-- stay up for `results_seconds` before the next round starts by itself.
ALTER TABLE imposter_games
    ADD COLUMN read_seconds INTEGER NOT NULL DEFAULT 20 CHECK (read_seconds >= 1);
ALTER TABLE imposter_games
    ADD COLUMN vote_seconds INTEGER NOT NULL DEFAULT 30 CHECK (vote_seconds >= 1);
ALTER TABLE imposter_games
    ADD COLUMN results_seconds INTEGER NOT NULL DEFAULT 15 CHECK (results_seconds >= 1);

-- Both in milliseconds since the Unix epoch, on the server's clock.
-- `deadline` is when the round's current step ends: reading, the
-- countdown and showing answers, voting, or the results before the next
-- round. NULL once revealed when there is no next round.
-- `answer_at` is when the countdown reaches zero, NULL until it starts.
ALTER TABLE imposter_rounds ADD COLUMN deadline INTEGER;
ALTER TABLE imposter_rounds ADD COLUMN answer_at INTEGER;

-- A vote is a selection until it is submitted. Selections are submitted
-- automatically when voting ends. Votes cast before this were final.
ALTER TABLE imposter_votes ADD COLUMN submitted INTEGER NOT NULL DEFAULT 1;

-- Players who have read their question this round.
CREATE TABLE imposter_ready (
    round_id   TEXT NOT NULL REFERENCES imposter_rounds(id) ON DELETE CASCADE,
    player_id  TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    PRIMARY KEY (round_id, player_id)
);
