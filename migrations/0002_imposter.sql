-- Tables for the "imposter" game type.

-- Per-game settings.
CREATE TABLE imposter_games (
    game_id        TEXT PRIMARY KEY NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    num_imposters  INTEGER NOT NULL CHECK (num_imposters >= 1)
);

-- Pool of yes/no prompts handed to non-imposters.
CREATE TABLE imposter_prompts (
    id    INTEGER PRIMARY KEY AUTOINCREMENT,
    text  TEXT NOT NULL UNIQUE
);

CREATE TABLE imposter_rounds (
    id            TEXT PRIMARY KEY NOT NULL,
    game_id       TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    round_number  INTEGER NOT NULL,
    prompt_id     INTEGER NOT NULL REFERENCES imposter_prompts(id),
    phase         TEXT NOT NULL DEFAULT 'answering'
                  CHECK (phase IN ('answering', 'voting', 'revealed')),
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (game_id, round_number)
);

CREATE TABLE imposter_round_imposters (
    round_id   TEXT NOT NULL REFERENCES imposter_rounds(id) ON DELETE CASCADE,
    player_id  TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    PRIMARY KEY (round_id, player_id)
);

CREATE TABLE imposter_votes (
    round_id   TEXT NOT NULL REFERENCES imposter_rounds(id) ON DELETE CASCADE,
    voter_id   TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    target_id  TEXT NOT NULL REFERENCES players(id) ON DELETE CASCADE,
    PRIMARY KEY (round_id, voter_id)
);

INSERT INTO imposter_prompts (text) VALUES
    ('Have you ever been to another country?'),
    ('Do you like pineapple on pizza?'),
    ('Have you ever broken a bone?'),
    ('Can you swim?'),
    ('Do you have a pet?'),
    ('Have you ever been on a plane?'),
    ('Do you drink coffee every day?'),
    ('Have you ever met a celebrity?'),
    ('Can you ride a bike?'),
    ('Do you prefer mornings over nights?'),
    ('Have you ever stayed up all night?'),
    ('Do you play a musical instrument?'),
    ('Have you ever been camping?'),
    ('Do you like spicy food?'),
    ('Have you ever lost your phone?'),
    ('Can you cook a full meal from scratch?'),
    ('Have you ever been on TV?'),
    ('Do you sing in the shower?'),
    ('Have you ever won a contest?'),
    ('Do you believe in ghosts?'),
    ('Have you ever gotten a speeding ticket?'),
    ('Do you prefer cats over dogs?'),
    ('Have you ever been to a concert?'),
    ('Can you speak more than one language?'),
    ('Have you ever fallen asleep in a movie theater?'),
    ('Do you like roller coasters?'),
    ('Have you ever eaten something off the floor?'),
    ('Do you read before bed?'),
    ('Have you ever dyed your hair?'),
    ('Would you go to space if given the chance?');
