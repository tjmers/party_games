-- Core tables shared by every game type.

CREATE TABLE games (
    id          TEXT PRIMARY KEY NOT NULL,
    game_type   TEXT NOT NULL,
    status      TEXT NOT NULL DEFAULT 'lobby'
                CHECK (status IN ('lobby', 'in_progress', 'finished')),
    created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TABLE players (
    id          TEXT PRIMARY KEY NOT NULL,
    game_id     TEXT NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (game_id, name)
);

CREATE INDEX idx_players_game_id ON players(game_id);
