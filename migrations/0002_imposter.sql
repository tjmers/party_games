-- Tables for the "imposter" game type.
--
-- The prompts themselves aren't seeded here: they come from
-- `data/imposter_prompts.json`, loaded on startup when the table is empty.

-- Game modes: how players answer a round's prompt. A game is created with
-- a set of enabled modes (by default, those marked `enabled_by_default`).
-- Before each round of a game with more than one mode, a player picks it.
CREATE TABLE imposter_modes (
    id                  TEXT PRIMARY KEY NOT NULL,
    name                TEXT NOT NULL,
    enabled_by_default  INTEGER NOT NULL DEFAULT 1,
    sort_order          INTEGER NOT NULL
);

INSERT INTO imposter_modes (id, name, enabled_by_default, sort_order) VALUES
    ('raise_hand', 'Raise your hand',  1, 1),
    ('point',      'Point at someone', 1, 2),
    ('fingers',    'Fingers',          1, 3),
    ('object',     'Grab an object',   0, 4),
    ('emote',      'Emote',            1, 5);

-- Per-game settings. A game runs for `num_rounds` rounds and finishes once
-- the last is revealed.
--
-- Rounds run on timers: the chooser gets `choose_seconds` to pick a mode.
-- Reading the prompt ends when every player is ready or `read_seconds`
-- runs out, then a synced countdown tells everyone when to answer. Voting
-- ends when everyone has submitted or `vote_seconds` runs out. The results
-- stay up for `results_seconds` before the next round starts by itself.
CREATE TABLE imposter_games (
    game_id          TEXT PRIMARY KEY NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    num_imposters    INTEGER NOT NULL CHECK (num_imposters >= 1),
    num_rounds       INTEGER NOT NULL DEFAULT 5  CHECK (num_rounds >= 1),
    choose_seconds   INTEGER NOT NULL DEFAULT 15 CHECK (choose_seconds >= 1),
    read_seconds     INTEGER NOT NULL DEFAULT 20 CHECK (read_seconds >= 1),
    vote_seconds     INTEGER NOT NULL DEFAULT 30 CHECK (vote_seconds >= 1),
    results_seconds  INTEGER NOT NULL DEFAULT 15 CHECK (results_seconds >= 1)
);

-- The modes each game plays with.
CREATE TABLE imposter_game_modes (
    game_id  TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    mode     TEXT NOT NULL REFERENCES imposter_modes(id),
    PRIMARY KEY (game_id, mode)
);

-- Pool of prompts handed to non-imposters, each answered the way its mode
-- says.
CREATE TABLE imposter_prompts (
    id    INTEGER PRIMARY KEY AUTOINCREMENT,
    mode  TEXT NOT NULL REFERENCES imposter_modes(id),
    text  TEXT NOT NULL UNIQUE
);

CREATE INDEX idx_imposter_prompts_mode ON imposter_prompts(mode);

-- `phase` is `choosing` while a player picks the round's mode; until then
-- the round has no mode or prompt. `chooser_id` is who picks, NULL when the
-- game has only one mode (nobody picks).
--
-- `deadline` and `answer_at` are in milliseconds since the Unix epoch, on
-- the server's clock. `deadline` is when the round's current step ends:
-- choosing, reading, the countdown and showing answers, voting, or the
-- results before the next round. NULL once revealed when there is no next
-- round. `answer_at` is when the countdown reaches zero, NULL until it
-- starts.
CREATE TABLE imposter_rounds (
    id            TEXT PRIMARY KEY NOT NULL,
    game_id       TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    round_number  INTEGER NOT NULL,
    phase         TEXT NOT NULL DEFAULT 'answering'
                  CHECK (phase IN ('choosing', 'answering', 'voting', 'revealed')),
    chooser_id    TEXT REFERENCES players(id) ON DELETE SET NULL,
    mode          TEXT REFERENCES imposter_modes(id),
    prompt_id     INTEGER REFERENCES imposter_prompts(id),
    deadline      INTEGER,
    answer_at     INTEGER,
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (game_id, round_number)
);

CREATE INDEX idx_imposter_rounds_chooser ON imposter_rounds(game_id, chooser_id);

CREATE TABLE imposter_round_imposters (
    round_id   TEXT NOT NULL REFERENCES imposter_rounds(id) ON DELETE CASCADE,
    player_id  TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    PRIMARY KEY (round_id, player_id)
);

-- Players who have read their prompt this round.
CREATE TABLE imposter_ready (
    round_id   TEXT NOT NULL REFERENCES imposter_rounds(id) ON DELETE CASCADE,
    player_id  TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    PRIMARY KEY (round_id, player_id)
);

-- A vote is a selection until it is submitted. Selections are submitted
-- automatically when voting ends.
CREATE TABLE imposter_votes (
    round_id   TEXT NOT NULL REFERENCES imposter_rounds(id) ON DELETE CASCADE,
    voter_id   TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    target_id  TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    submitted  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (round_id, voter_id)
);
