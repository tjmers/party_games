-- Imposter games are played in sets. A set is up to 3 rounds of one mode
-- with the same imposters throughout; voting an imposter out ends it early.
-- The game's last set is always the written final.

-- `num_sets` replaces `num_rounds`. `write_seconds` is how long players get
-- to type their answer in written rounds.
ALTER TABLE imposter_games RENAME COLUMN num_rounds TO num_sets;
ALTER TABLE imposter_games ADD COLUMN write_seconds INTEGER NOT NULL DEFAULT 60
    CHECK (write_seconds >= 1);

-- Which set a round belongs to, and its place in it (1-based). `ends_set`
-- is set when the round is revealed: an imposter was voted out, or it was
-- the set's last round.
ALTER TABLE imposter_rounds ADD COLUMN set_number INTEGER NOT NULL DEFAULT 1;
ALTER TABLE imposter_rounds ADD COLUMN round_in_set INTEGER NOT NULL DEFAULT 1;
ALTER TABLE imposter_rounds ADD COLUMN ends_set INTEGER NOT NULL DEFAULT 0;

-- Rounds played before sets existed each stood alone.
UPDATE imposter_rounds SET set_number = round_number, round_in_set = 1, ends_set = 1;

-- In written rounds the imposters get a similar but different prompt.
ALTER TABLE imposter_prompts ADD COLUMN imposter_text TEXT;

-- The written final. It's never enabled by a host: the last set always uses
-- it.
INSERT INTO imposter_modes (id, name, enabled_by_default, sort_order) VALUES
    ('written', 'Write an answer', 0, 6);

-- Answers typed in written rounds.
CREATE TABLE imposter_answers (
    round_id   TEXT NOT NULL REFERENCES imposter_rounds(id) ON DELETE CASCADE,
    player_id  TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    text       TEXT NOT NULL,
    PRIMARY KEY (round_id, player_id)
);
