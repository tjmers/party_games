-- no-transaction
-- Game modes. Each prompt belongs to a mode, which says how players answer
-- it: raising a hand, pointing at someone, holding up fingers, grabbing an
-- object or acting something out. A game is created with a set of enabled
-- modes (by default, the modes marked `enabled_by_default`). Before each
-- round of a game with more than one mode, a player picks the mode.
--
-- `imposter_rounds` is rebuilt to allow the new `choosing` phase and a
-- round without a prompt yet. Foreign keys are switched off while it is
-- rebuilt so dropping the old table doesn't cascade to its votes, which is
-- why this migration manages its own transaction.

PRAGMA foreign_keys = OFF;

BEGIN;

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

-- The modes each game plays with.
CREATE TABLE imposter_game_modes (
    game_id  TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    mode     TEXT NOT NULL REFERENCES imposter_modes(id),
    PRIMARY KEY (game_id, mode)
);

-- The existing prompts are all yes/no questions: raise your hand for yes.
-- Existing games keep playing with only those.
INSERT INTO imposter_game_modes (game_id, mode)
    SELECT game_id, 'raise_hand' FROM imposter_games;

-- How long the chooser gets before a mode is picked for them.
ALTER TABLE imposter_games
    ADD COLUMN choose_seconds INTEGER NOT NULL DEFAULT 15 CHECK (choose_seconds >= 1);

ALTER TABLE imposter_prompts
    ADD COLUMN mode TEXT NOT NULL DEFAULT 'raise_hand' REFERENCES imposter_modes(id);

CREATE INDEX idx_imposter_prompts_mode ON imposter_prompts(mode);

INSERT INTO imposter_prompts (mode, text) VALUES
    ('point', 'Point at the person most likely to become famous.'),
    ('point', 'Point at the person you''d want with you in a zombie apocalypse.'),
    ('point', 'Point at the best cook in the room.'),
    ('point', 'Point at the person most likely to be late.'),
    ('point', 'Point at the person who would survive longest on a desert island.'),
    ('point', 'Point at the funniest person here.'),
    ('point', 'Point at the person most likely to cry at a movie.'),
    ('point', 'Point at the person you''d trust with a secret.'),
    ('point', 'Point at the person most likely to win a dance-off.'),
    ('point', 'Point at the person who spends the most time on their phone.'),
    ('point', 'Point at the person most likely to adopt ten cats.'),
    ('point', 'Point at the person who would make the best teacher.'),
    ('fingers', 'How many hours did you sleep last night?'),
    ('fingers', 'How many siblings do you have?'),
    ('fingers', 'Out of 10, how much do you like pineapple on pizza?'),
    ('fingers', 'How many countries have you visited?'),
    ('fingers', 'How many cups of coffee or tea did you have today?'),
    ('fingers', 'Out of 10, how good are you at singing?'),
    ('fingers', 'How many pets have you had in your life?'),
    ('fingers', 'Out of 10, how scary are spiders?'),
    ('fingers', 'How many times have you moved house?'),
    ('fingers', 'Out of 10, how much do you enjoy camping?'),
    ('fingers', 'How many apps on your phone do you use every day?'),
    ('fingers', 'Out of 10, how good are you at keeping plants alive?'),
    ('object', 'Grab something blue.'),
    ('object', 'Grab something you could use as a hat.'),
    ('object', 'Grab the softest thing you can reach.'),
    ('object', 'Grab something you would bring to a desert island.'),
    ('object', 'Grab something that makes a noise.'),
    ('object', 'Grab something older than you.'),
    ('object', 'Grab something you could write with.'),
    ('object', 'Grab something that fits in your pocket.'),
    ('object', 'Grab something round.'),
    ('object', 'Grab something you''d give as a terrible gift.'),
    ('emote', 'Act out your favourite sport.'),
    ('emote', 'Act out how you feel on a Monday morning.'),
    ('emote', 'Act out your dream job.'),
    ('emote', 'Act out your favourite animal.'),
    ('emote', 'Act out what you do when you get home.'),
    ('emote', 'Act out your reaction to winning the lottery.'),
    ('emote', 'Act out your favourite food.'),
    ('emote', 'Act out how you dance at a wedding.'),
    ('emote', 'Act out stepping on a LEGO brick.'),
    ('emote', 'Act out your morning routine.'),
    ('emote', 'Act out your favourite movie.'),
    ('emote', 'Act out the weather today.');

-- `phase` gains `choosing`: a player is picking the round's mode. Until
-- then the round has no mode or prompt. `chooser_id` is who picks, NULL
-- when the game has only one mode (nobody picks).
CREATE TABLE imposter_rounds_new (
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

INSERT INTO imposter_rounds_new
    (id, game_id, round_number, phase, mode, prompt_id, deadline, answer_at, created_at)
SELECT id, game_id, round_number, phase, 'raise_hand', prompt_id, deadline, answer_at, created_at
FROM imposter_rounds;

DROP TABLE imposter_rounds;
ALTER TABLE imposter_rounds_new RENAME TO imposter_rounds;

CREATE INDEX idx_imposter_rounds_chooser ON imposter_rounds(game_id, chooser_id);

COMMIT;

PRAGMA foreign_keys = ON;
