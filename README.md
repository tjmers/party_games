# Party Games API

A Rust ([axum](https://github.com/tokio-rs/axum) + SQLite) backend for in-person party games. Every game shares a `games` table, and each game type has its own tables.

The only game type so far is **imposter**. Each round, the server secretly picks `num_imposters` players to be imposters. Everyone else sees the same yes/no prompt. Players answer at the same time in person with a thumbs up or down, then vote on who they think an imposter is.

## Running

```sh
cargo run                       # listens on 0.0.0.0:6767, database in ./party_games.db
cargo test                      # unit + integration tests (in-memory SQLite)
```

| Env var        | Default                            |
|----------------|------------------------------------|
| `DATABASE_URL` | `sqlite://party_games.db?mode=rwc` |
| `BIND_ADDR`    | `0.0.0.0:6767`                     |
| `RUST_LOG`     | `party_games=info,tower_http=info` |
| `STATIC_DIR`   | `frontend/dist`                    |

Migrations in `migrations/` run on startup.

## Frontend

A React + Vite + TypeScript app lives in `frontend/`. Open `/` on a TV or laptop to host a game. The TV shows a QR code, and players scan it to join on their phones.

```sh
cd frontend
npm install
npm run build     # writes frontend/dist, which `cargo run` then serves on :6767
npm test          # reducer unit tests (vitest)
npm run dev       # dev server on :5173, proxying /api (REST + WebSockets) to :6767
```

When `frontend/dist` exists, the server serves it, falling back to `index.html` for client-side routes. Set `STATIC_DIR` to serve the build from somewhere else. Unknown `/api/...` paths still return a JSON 404.

Pages:

| Path | Who | |
|---|---|---|
| `/` | host | Create a game or paste a join link |
| `/tv/{game_id}` | shared screen | Lobby with a QR code, live vote progress and the reveal. Uses the TV socket, so it never shows secrets |
| `/join/{game_id}` | phone | Enter a name |
| `/play/{game_id}` | phone | Hold-to-reveal question, voting and results. Each phone keeps its `player_id` in localStorage, so a reload resumes |

For phones to reach the game, open the TV page at the machine's LAN address (e.g. `http://192.168.1.20:6767`), not `localhost`. The QR code is built from the page's own URL.

## API

Every path is under `/api/v1`. Errors return `{"error": "..."}` with a 4xx/5xx status. A malformed JSON body returns 422.

### Games and players

| Method | Path | Body | Notes |
|---|---|---|---|
| `POST` | `/game` | `{"game_type": "imposter", "num_imposters": 1, "num_rounds": 5}` | 201. Returns the game with `settings` and `players`. `num_imposters` is 1–10, `num_rounds` is 1–50 |
| `GET` | `/game/{game_id}` | | Game, settings and players |
| `POST` | `/player` | `{"game_id": "...", "name": "Ann"}` | 201. Only allowed while the game is in `lobby`. Names are unique within a game |
| `GET` | `/game/{game_id}/players` | | |

Game `status` is `lobby`, then `in_progress` (once the first round starts), then `finished` (automatically, once round `num_rounds` is revealed).

### Imposter rounds (`/game/{game_id}/imposter`)

A round moves through the phases `answering`, then `voting`, then `revealed`.

| Method | Path | Body | Notes |
|---|---|---|---|
| `POST` | `/rounds` | | Starts the next round. Needs at least `num_imposters + 2` players, and the previous round must be revealed. Returns 409 once all `num_rounds` rounds have been played |
| `GET` | `/rounds/current?player_id=` | | Current round. With `player_id`, the response includes that player's `assignment` |
| `POST` | `/rounds/current/voting` | | Ends in-person answering and opens voting |
| `POST` | `/rounds/current/votes` | `{"voter_id": "...", "target_id": "..."}` | Players can change their vote. The round reveals automatically once everyone has voted |
| `POST` | `/rounds/current/reveal` | | Reveals before everyone has voted |
| `GET` | `/rounds/{round_number}?player_id=` | | Any past round |

Round view:

```json
{
  "round_number": 1,
  "phase": "revealed",
  "votes_cast": 4,
  "total_players": 4,
  "assignment": { "player_id": "...", "is_imposter": false, "prompt": "Can you swim?" },
  "result": {
    "round_number": 1,
    "prompt": "Can you swim?",
    "imposter_ids": ["..."],
    "votes": [{ "voter_id": "...", "target_id": "..." }],
    "tally": [{ "player_id": "...", "votes": 3 }],
    "most_voted": ["..."],
    "imposters_caught": true
  }
}
```

`assignment` is `null` unless you pass `player_id`. Imposters get `"prompt": null`. `result` is `null` until the round is revealed. `imposters_caught` is true only when exactly one player got the most votes and that player is an imposter. A tie counts as not caught.

### WebSocket: `GET /game/{game_id}/ws?player_id=`

The socket is server-to-client only. All actions go through REST. On connect, the server sends a `snapshot`, then events as they happen:

| `type` | Fields |
|---|---|
| `snapshot` | `game`, `round` (a round view that includes this player's assignment) |
| `player_joined` | `player` |
| `round_started` | `round_number`, plus `assignment` when connected with `player_id` |
| `voting_started` | `round_number` |
| `vote_cast` | `round_number`, `voter_id` (who voted, not whom they voted for), `votes`, `total` |
| `round_revealed` | `result` |
| `game_ended` | Sent right after the final round's `round_revealed`. The socket closes after this |

### TV WebSocket: `GET /game/{game_id}/imposter/tv`

For a shared screen. Never carries secrets: no assignments, and imposters and the prompt only appear in `round_revealed`. Returns 404 for an unknown game and 400 if the game isn't an imposter game. The socket gets the same events as above, with two differences:

- The `snapshot` has `"viewer": "tv"` and `voter_ids`, the players who have voted in the current round (`[]` when there's no round).
- After `round_started`, `voting_started` and `round_revealed`, the server also sends `{ "type": "phase_changed", "round_number": 1, "phase": "answering" | "voting" | "revealed" }`.

There's no authentication. Anyone who knows a `player_id` can see that player's assignment and vote as them.

## Adding a game type

1. Add a migration with the new type's tables.
2. Add a variant to `GameType`, `CreateGameRequest` and `GameSettings` in `src/games/mod.rs`, and handle it in the `match` arms there.
3. Create `src/games/<name>/` with its models and router, and nest the router in `src/routes/mod.rs`.
