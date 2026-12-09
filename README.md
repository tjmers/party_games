# Party Games

Party games for playing in person. One screen (a TV or laptop) hosts the game, and everyone plays on their phones.

The only game so far is **Imposter**. Each round, the server secretly picks some players to be imposters. Everyone else sees the same prompt. Players answer at the same time in person, then vote on who they think an imposter is.

How players answer depends on the round's game mode:

| Mode | Players… |
|---|---|
| ✋ Raise your hand | raise a hand, or don't, for a yes/no question |
| 👉 Point at someone | point at the player who fits the prompt |
| 🖐️ Fingers | hold up a number of fingers |
| 📦 Grab an object | grab an object that fits the prompt |
| 🎭 Emote | act the prompt out |

The host picks which modes a game uses. The modes, which of them are on by default (all but Grab an object), and each mode's prompts live in the database. When a game has more than one mode, a player picks the mode before each round. Pickers are drawn at random without replacement: nobody picks twice until everyone has picked once.

## How to play

1. Build the frontend and start the server:

   ```sh
   cd frontend && npm install && npm run build && cd ..
   cargo run      # serves the app on :6767
   ```

2. On the TV or laptop, open the app at the machine's LAN address (e.g. `http://192.168.1.20:6767`), not `localhost`, and create a game. Pick the number of imposters and rounds, the game modes, and how long players get to pick a mode, to read, to vote and to look at the results. The QR code is built from the page's own URL, so phones need an address they can reach.
3. Players scan the QR code on their phones and enter a name.
4. Start the game from the TV. Phones can't start it or move it on.
5. Each round with more than one mode starts with a player picking the mode on their phone. If they run out of time, one is picked at random.
6. Players hold to reveal their prompt and press **I'm ready**. When everyone is ready, or the read time runs out, every screen counts down 3, 2, 1. On zero, everyone answers in person at the same moment, the way the mode says.
7. A few seconds later voting opens. Players tap who they think the imposter is and press **Submit vote**. When time runs out, a player who selected someone but didn't submit has that selection counted. The TV shows who is ready, live vote progress and the reveal, and has a **Reveal now** button.
8. After the results, the next round starts on its own timer. The TV can also start it early.

Pages:

| Path | Who | |
|---|---|---|
| `/` | host | Create a game or paste a join link |
| `/tv/{game_id}` | shared screen | Lobby with a QR code and the start button, who is picking the mode, ready status, the countdown, live vote progress and the reveal. Uses the TV socket, so it never shows secrets |
| `/join/{game_id}` | phone | Enter a name |
| `/play/{game_id}` | phone | Mode picker on your turn, hold-to-reveal prompt, ready button, countdown, voting and results. Each phone keeps its `player_id` in localStorage, so a reload resumes |

## Development

The backend is Rust ([axum](https://github.com/tokio-rs/axum) + SQLite). The frontend is a React + Vite + TypeScript app in `frontend/`.

```sh
cargo run                       # listens on 0.0.0.0:6767, database in ./party_games.db
cargo test                      # unit + integration tests (in-memory SQLite)

cd frontend
npm install
npm run build     # writes frontend/dist, which `cargo run` then serves on :6767
npm test          # reducer unit tests (vitest)
npm run dev       # dev server on :5173, proxying /api (REST + WebSockets) to :6767
```

| Env var        | Default                            |
|----------------|------------------------------------|
| `DATABASE_URL` | `sqlite://party_games.db?mode=rwc` |
| `BIND_ADDR`    | `0.0.0.0:6767`                     |
| `RUST_LOG`     | `party_games=info,tower_http=info` |
| `STATIC_DIR`   | `frontend/dist`                    |

Migrations in `migrations/` run on startup. The imposter prompts come from `data/imposter_prompts.json`, which is compiled into the server and loaded on startup when the prompts table is empty. To pick up changes to the file in an existing database, delete the database and restart. A prompt can italicise a title with `<i>…</i>`.

When `frontend/dist` exists, the server serves it, falling back to `index.html` for client-side routes. Set `STATIC_DIR` to serve the build from somewhere else. Unknown `/api/...` paths still return a JSON 404.

## How it works

Every game shares a `games` table, and each game type has its own tables.

### API

Every path is under `/api/v1`. Errors return `{"error": "..."}` with a 4xx/5xx status. A malformed JSON body returns 422.

There's no authentication. Anyone who knows a `player_id` can see that player's assignment and vote as them.

#### Games and players

| Method | Path | Body | Notes |
|---|---|---|---|
| `POST` | `/game` | `{"game_type": "imposter", "num_imposters": 1, "num_rounds": 5, "modes": ["raise_hand", "point"], "choose_seconds": 15, "read_seconds": 20, "vote_seconds": 30, "results_seconds": 15}` | 201. Returns the game with `settings` and `players`. `num_imposters` is 1–10, `num_rounds` is 1–50. `modes` is optional: left out or empty, the game gets the modes enabled by default. An unknown mode returns 422. The `*_seconds` timers are 3–300 and optional (defaults shown) |
| `GET` | `/game/{game_id}` | | Game, settings, players and `max_players` |
| `POST` | `/player` | `{"game_id": "...", "name": "Ann"}` | 201. Names are unique within a game. Returns 409 if the lobby is closed or full. Imposter lobbies hold up to 32 players |
| `GET` | `/game/{game_id}/players` | | |
| `DELETE` | `/game/{game_id}/players/{name}` | | Kicks a player by name and returns them. URL-encode the name (`Ann%20Lee`). 404 if there's no such player, 409 once the game has finished. Not used by the frontend; see [Kicking a player](#kicking-a-player) |
| `GET` | `/imposter/modes` | | Every mode: `[{"id": "raise_hand", "name": "Raise your hand", "enabled_by_default": true}, ...]`. Ids are `raise_hand`, `point`, `fingers`, `object` and `emote` |

#### Kicking a player

```sh
curl -X DELETE http://localhost:6767/api/v1/game/$GAME_ID/players/Ann%20Lee
```

The player's row is deleted along with everything tied to it in every round: whether they were an imposter, whether they were ready, the votes they cast, and the votes cast for them. Those voters can vote again. Past results change to match. If the current round was only waiting on the kicked player, it moves on: a mode is picked at random when they were choosing, the countdown starts when everyone left is ready, and the round is revealed when everyone left has voted. A game left with fewer than `num_imposters + 2` players can't start another round. The kicked player's phone goes back to the join page. In the lobby they can join again.

Game `status` is `lobby`, then `in_progress` (once the first round starts), then `finished` (automatically, once round `num_rounds` is revealed).

#### Imposter rounds (`/game/{game_id}/imposter`)

A round moves through the phases `choosing`, then `answering`, then `voting`, then `revealed`. The server drives it with timers. All times are milliseconds since the Unix epoch on the server's clock:

1. **Choosing.** Only in games with more than one mode. `chooser_id` is the player picking the mode: whoever has picked the fewest times so far, at random among ties. `deadline` is the start time plus `choose_seconds`, when a mode is picked at random. Rounds of a single-mode game start in answering, with `chooser_id` set to `null`.
2. **Answering (reading).** `deadline` is the start time plus `read_seconds`. Players mark themselves ready.
3. **Answering (countdown).** When everyone is ready or the deadline passes, the server sets `answer_at` (3 s later). That is the moment everyone answers. `deadline` moves to 4 s after `answer_at`.
4. **Voting.** At that deadline, voting opens with `deadline` set to now plus `vote_seconds`. Selections are saved as they're made. The round reveals once everyone has submitted, at the deadline (counting unsubmitted selections), or on `/reveal`.
5. **Revealed.** `deadline` is when the next round starts on its own (`results_seconds` later), or `null` after the last round.

Timers survive a server restart.

| Method | Path | Body | Notes |
|---|---|---|---|
| `POST` | `/rounds` | | Starts the first round, or the next one early. Needs at least `num_imposters + 2` players, and the previous round must be revealed. Returns 409 once all `num_rounds` rounds have been played |
| `GET` | `/rounds/current?player_id=` | | Current round. With `player_id`, the response includes that player's `assignment` once the mode is picked |
| `POST` | `/rounds/current/mode` | `{"player_id": "...", "mode": "point"}` | The chooser picks the round's mode, which starts reading. 409 outside choosing or if it isn't this player's turn, 400 if the mode isn't enabled in this game |
| `POST` | `/rounds/current/ready` | `{"player_id": "..."}` | Marks the player as having read the prompt. Starts the countdown once everyone is ready. 409 outside reading |
| `PUT` | `/rounds/current/selection` | `{"voter_id": "...", "target_id": "..."}` | Selects (or changes) a vote without submitting it. Returns the round view with `own_vote` |
| `POST` | `/rounds/current/votes` | `{"voter_id": "...", "target_id": "..."}` | Submits the vote. It can't be changed afterwards (409). The round reveals once everyone has submitted |
| `POST` | `/rounds/current/reveal` | | Reveals before everyone has voted |
| `GET` | `/rounds/{round_number}?player_id=` | | Any past round |

Round view:

```json
{
  "round_number": 1,
  "phase": "revealed",
  "chooser_id": "...",
  "mode": "raise_hand",
  "deadline": 1796842549200,
  "answer_at": 1796842545200,
  "ready_ids": ["..."],
  "votes_cast": 4,
  "total_players": 4,
  "assignment": { "player_id": "...", "is_imposter": false, "prompt": "Can you swim?" },
  "own_vote": { "target_id": "...", "submitted": true },
  "result": {
    "round_number": 1,
    "mode": "raise_hand",
    "prompt": "Can you swim?",
    "imposter_ids": ["..."],
    "votes": [{ "voter_id": "...", "target_id": "..." }],
    "tally": [{ "player_id": "...", "votes": 3 }],
    "most_voted": ["..."],
    "imposters_caught": true
  }
}
```

`votes_cast` counts submitted votes only. `mode` is `null` while choosing. `assignment` and `own_vote` are `null` unless you pass `player_id`, and `assignment` is also `null` while choosing. Imposters get `"prompt": null`. `result` is `null` until the round is revealed. `imposters_caught` is true only when exactly one player got the most votes and that player is an imposter. A tie counts as not caught.

#### WebSocket: `GET /game/{game_id}/ws?player_id=`

The socket is server-to-client only. All actions go through REST. On connect, the server sends a `snapshot`, then events as they happen. Every message also carries `server_time` (ms since the epoch), so clients can correct for clock skew and show the countdown at the same moment:

| `type` | Fields |
|---|---|
| `snapshot` | `game`, `round` (a round view that includes this player's assignment) |
| `player_joined` | `player` |
| `player_removed` | `player`, plus the current round's `round_number` (`null` before the first round), `ready_ids`, `voter_ids` (who submitted) and `total` after the removal. A kicked player's own socket closes after this |
| `round_started` | `round_number`, `phase` (`choosing`, or `answering` in a single-mode game), `chooser_id`, `mode`, `deadline` (end of choosing or reading), plus `assignment` when connected with `player_id` and the round has a mode |
| `mode_chosen` | `round_number`, `mode`, `deadline` (end of reading), plus `assignment` when connected with `player_id` |
| `player_ready` | `round_number`, `player_id`, `ready`, `total` |
| `countdown_started` | `round_number`, `answer_at` (answer now), `voting_at` |
| `voting_started` | `round_number`, `deadline` |
| `vote_cast` | `round_number`, `voter_id` (who submitted, not whom they voted for), `votes`, `total` |
| `round_revealed` | `result`, `next_round_at` (`null` after the last round) |
| `game_ended` | Sent right after the final round's `round_revealed`. The socket closes after this |

#### TV WebSocket: `GET /game/{game_id}/imposter/tv`

For a shared screen. Never carries secrets: no assignments, and imposters and the prompt only appear in `round_revealed`. Returns 404 for an unknown game and 400 if the game isn't an imposter game. The socket gets the same events as above, with two differences:

- The `snapshot` has `"viewer": "tv"` and `voter_ids`, the players who have voted in the current round (`[]` when there's no round).
- After `round_started`, `mode_chosen`, `voting_started` and `round_revealed`, the server also sends `{ "type": "phase_changed", "round_number": 1, "phase": "choosing" | "answering" | "voting" | "revealed" }`.

### Adding a game type

1. Add a migration with the new type's tables.
2. Add a variant to `GameType`, `CreateGameRequest` and `GameSettings` in `src/games/mod.rs`, and handle it in the `match` arms there.
3. Create `src/games/<name>/` with its models and router, and nest the router in `src/routes/mod.rs`.
