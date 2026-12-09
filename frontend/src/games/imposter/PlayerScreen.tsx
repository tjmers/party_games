import { useRef, useState, type Dispatch } from "react";
import { Link, Navigate, useParams } from "react-router-dom";
import { ApiError, api, socketPaths } from "../../api/client";
import type { Assignment, GameDetail, Mode, Player, RoundView } from "../../api/types";
import { Button, Centered, ConnectionDot, ErrorToast, Loading, PromptText } from "../../components/ui";
import { useAction } from "../../hooks/useAction";
import { useImposterGame } from "../../hooks/useImposterGame";
import { session } from "../../lib/session";
import { MODES, modeLabel } from "./modes";
import { ResultPanel } from "./Result";
import { type Action, playerName, roundLabel } from "./state";
import { Countdown, TimeLeft, secondsLeft, useNow } from "./Timers";

const UNKNOWN_PLAYER = "unknown-player";

type Run = (name: string, action: () => Promise<unknown>) => Promise<boolean>;

/** A player's phone. Uses the player socket, which carries this player's secret assignment. */
export default function PlayerScreen() {
  const { gameId = "" } = useParams();
  const playerId = session.playerId(gameId);
  const path = playerId ? socketPaths.player(gameId, playerId) : null;
  const { state, dispatch, connected, fatal, serverNow } = useImposterGame(path, () => checkPlayer(gameId, playerId));
  const { run, pending, error, clearError } = useAction();
  const now = useNow(serverNow);
  const joinPath = `/join/${encodeURIComponent(gameId)}`;

  if (!playerId) return <Navigate to={joinPath} replace />;
  if (fatal === UNKNOWN_PLAYER) {
    session.setPlayerId(gameId, null);
    return <Navigate to={joinPath} replace />;
  }
  if (fatal)
    return (
      <Centered>
        <h1>{fatal}</h1>
        <Link to="/">Back home</Link>
      </Centered>
    );

  const { game, round } = state;
  if (!game) return <Loading />;
  const me = game.players.find((p) => p.id === playerId);

  let body;
  if (game.status === "finished") {
    body = (
      <div className="stack">
        <h1 className="center">Game over</h1>
        {round?.result && <MyOutcome round={round} playerId={playerId} />}
        {round?.result && <ResultPanel game={game} result={round.result} compact />}
        <p className="muted center">Thanks for playing!</p>
        <Link className="btn btn-primary btn-lg" to="/">
          Home
        </Link>
      </div>
    );
  } else if (!round) {
    body = (
      <div className="stack">
        <h2>You're in!</h2>
        <p className="muted">Waiting for everyone to join. The game starts from the TV.</p>
        <ul className="name-list">
          {game.players.map((p) => (
            <li key={p.id} className={p.id === playerId ? "me" : ""}>
              {p.name}
            </li>
          ))}
        </ul>
      </div>
    );
  } else if (round.phase === "choosing") {
    const choosing = round.chooser_id === playerId;
    body = (
      <div className="stack">
        <div className="row spread">
          <p className="label">{roundLabel(game, round.round_number)}</p>
          <TimeLeft deadline={round.deadline} now={now} total={game.settings.choose_seconds} />
        </div>
        {choosing ? (
          <>
            <h2>Your turn: pick the game</h2>
            <p className="muted small">Everyone answers this round's prompt this way. If time runs out, one is picked at random.</p>
            <ul className="mode-grid">
              {game.settings.modes.map((mode) => (
                <li key={mode}>
                  <Button
                    variant="secondary"
                    size="lg"
                    className="mode-option"
                    onClick={() => run(`mode:${mode}`, () => api.chooseMode(gameId, playerId, mode))}
                    pending={pending === `mode:${mode}`}
                    disabled={pending?.startsWith("mode:")}
                  >
                    <span className="mode-emoji" aria-hidden>{MODES[mode].emoji}</span>
                    {MODES[mode].name}
                  </Button>
                </li>
              ))}
            </ul>
          </>
        ) : (
          <>
            <h2>{round.chooser_id ? playerName(game, round.chooser_id) : "Someone"} is picking the game…</h2>
            <div className="mode-chips">
              {game.settings.modes.map((mode) => (
                <span key={mode} className="mode-chip">
                  {modeLabel(mode)}
                </span>
              ))}
            </div>
          </>
        )}
      </div>
    );
  } else if (round.phase === "answering" && round.answer_at !== null) {
    body = (
      <div className="stack">
        <p className="label">{roundLabel(game, round.round_number)}</p>
        <Countdown answerAt={round.answer_at} now={now} mode={round.mode} />
      </div>
    );
  } else if (round.phase === "answering") {
    const ready = round.ready_ids.includes(playerId);
    body = (
      <div className="stack">
        <div className="row spread">
          <p className="label">{roundLabel(game, round.round_number)}</p>
          <TimeLeft deadline={round.deadline} now={now} total={game.settings.read_seconds} />
        </div>
        {round.mode && <span className="mode-banner">{modeLabel(round.mode)}</span>}
        {round.assignment ? (
          <SecretCard assignment={round.assignment} mode={round.mode} />
        ) : (
          <Loading label="Getting your prompt…" />
        )}
        {ready ? (
          <p className="ready-note">
            You're ready. Waiting for the others ({round.ready_ids.length} / {round.total_players})…
          </p>
        ) : (
          <Button size="lg" onClick={() => run("ready", () => api.markReady(gameId, playerId))} pending={pending === "ready"}>
            I've read it: I'm ready
          </Button>
        )}
        <p className="muted small center">
          When everyone's ready or time runs out, a countdown starts. On zero, everyone answers at once.
        </p>
      </div>
    );
  } else if (round.phase === "voting") {
    body = (
      <Voting
        key={round.round_number}
        gameId={gameId}
        game={game}
        round={round}
        playerId={playerId}
        now={now}
        run={run}
        pending={pending}
        dispatch={dispatch}
      />
    );
  } else {
    body = (
      <div className="stack">
        {round.result && <MyOutcome round={round} playerId={playerId} />}
        {round.result && <ResultPanel game={game} result={round.result} compact />}
        {round.deadline !== null && (
          <p className="muted center">Next round in {secondsLeft(round.deadline, now)}s</p>
        )}
      </div>
    );
  }

  return (
    <main className="page phone">
      <header className="topbar">
        <span className="me-name">{me?.name ?? "…"}</span>
        {game.status !== "finished" && <ConnectionDot connected={connected} />}
      </header>
      {body}
      <ErrorToast message={error} onClose={clearError} />
    </main>
  );
}

/** Press and hold to see your prompt (or that you're the imposter), so neighbours can't peek. */
function SecretCard({ assignment, mode }: { assignment: Assignment; mode: Mode | null }) {
  const display = mode ? MODES[mode] : null;
  const [shown, setShown] = useState(false);
  const show = () => setShown(true);
  const hide = () => setShown(false);

  return (
    <button
      type="button"
      className={`secret ${shown ? "secret-shown" : ""} ${shown && assignment.is_imposter ? "secret-imposter" : ""}`}
      onPointerDown={show}
      onPointerUp={hide}
      onPointerLeave={hide}
      onPointerCancel={hide}
      onKeyDown={(e) => (e.key === " " || e.key === "Enter") && show()}
      onKeyUp={hide}
      onContextMenu={(e) => e.preventDefault()}
    >
      {!shown ? (
        <>
          <span className="secret-icon" aria-hidden>👆</span>
          <span>Press and hold to see your prompt</span>
        </>
      ) : assignment.is_imposter ? (
        <>
          <span className="secret-title">You're the imposter</span>
          <span>You don't get a prompt. {display?.bluff ?? "Watch the others and bluff your answer!"}</span>
        </>
      ) : (
        <>
          <span className="label">Your prompt</span>
          <span className="secret-title"><PromptText text={assignment.prompt ?? ""} /></span>
          {display && <span className="secret-how">{display.how}</span>}
        </>
      )}
    </button>
  );
}

/**
 * Tap someone to select them, then submit. A selection is saved on the
 * server straight away, so it still counts if voting runs out first.
 */
function Voting({
  gameId,
  game,
  round,
  playerId,
  now,
  run,
  pending,
  dispatch,
}: {
  gameId: string;
  game: GameDetail;
  round: RoundView;
  playerId: string;
  now: number;
  run: Run;
  pending: string | null;
  dispatch: Dispatch<Action>;
}) {
  const [selected, setSelected] = useState(() => round.own_vote?.target_id ?? null);
  // Send selections one at a time so the server sees them in tap order.
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const submitted = round.own_vote?.submitted ?? false;
  const choice = submitted ? round.own_vote!.target_id : selected;

  const applyOwnVote = (view: RoundView) =>
    dispatch({ type: "own_vote", round_number: view.round_number, own_vote: view.own_vote });

  const select = (target: Player) => {
    setSelected(target.id);
    const next = queue.current.then(() =>
      run(`select:${target.id}`, async () => applyOwnVote(await api.selectVote(gameId, playerId, target.id))),
    );
    queue.current = next;
  };

  const submit = () =>
    selected &&
    run("submit", async () => {
      await queue.current;
      applyOwnVote(await api.submitVote(gameId, playerId, selected));
    });

  return (
    <div className="stack">
      <div className="row spread">
        <p className="label">{roundLabel(game, round.round_number)}</p>
        <TimeLeft deadline={round.deadline} now={now} total={game.settings.vote_seconds} />
      </div>
      <h2>Who's the imposter?</h2>
      <p className="muted small">
        {submitted
          ? "Your vote is in."
          : "Tap a player, then submit. If time runs out, whoever you've selected gets your vote."}
      </p>
      <ul className="vote-list">
        {game.players
          .filter((p) => p.id !== playerId)
          .map((p) => (
            <li key={p.id}>
              <Button
                variant={choice === p.id ? "primary" : "secondary"}
                size="lg"
                className="vote-btn"
                onClick={() => select(p)}
                disabled={submitted || pending === "submit"}
                aria-pressed={choice === p.id}
              >
                {p.name}
                {choice === p.id && <span className="tag">{submitted ? "your vote" : "selected"}</span>}
              </Button>
            </li>
          ))}
      </ul>
      {submitted ? (
        <p className="ready-note">Vote submitted ✓</p>
      ) : (
        <Button size="lg" onClick={submit} pending={pending === "submit"} disabled={!selected}>
          Submit vote
        </Button>
      )}
      <p className="muted small center">
        {round.votes_cast} / {round.total_players} voted
      </p>
    </div>
  );
}

function MyOutcome({ round, playerId }: { round: RoundView; playerId: string }) {
  const result = round.result!;
  const wasImposter = result.imposter_ids.includes(playerId);
  const myVote = result.votes.find((v) => v.voter_id === playerId)?.target_id;

  let text: string;
  if (wasImposter) {
    text = result.imposters_caught && result.most_voted.includes(playerId) ? "You were caught!" : "You fooled them!";
  } else if (!myVote) {
    text = "You didn't vote this round.";
  } else {
    text = result.imposter_ids.includes(myVote) ? "You spotted the imposter!" : "You were fooled!";
  }
  return <div className={`my-outcome ${wasImposter ? "my-outcome-imposter" : ""}`}>{text}</div>;
}

async function checkPlayer(gameId: string, playerId: string | null): Promise<string | null> {
  try {
    const game = await api.getGame(gameId);
    if (!playerId || !game.players.some((p) => p.id === playerId)) return UNKNOWN_PLAYER;
    return null;
  } catch (e) {
    return e instanceof ApiError && e.status === 404 ? "Game not found" : null;
  }
}
