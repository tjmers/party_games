-- A game now runs for a fixed number of rounds, chosen when it is created,
-- and finishes automatically once the last round is revealed.
-- Existing games get the default of 5.
ALTER TABLE imposter_games
    ADD COLUMN num_rounds INTEGER NOT NULL DEFAULT 5 CHECK (num_rounds >= 1);
