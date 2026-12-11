import { useRef, useState, type Dispatch, type FormEvent } from "react";
import { Link, Navigate, useParams } from "react-router-dom";
import { ApiError, api, socketPaths } from "../../api/client";
import type { Assignment, GameDetail, Mode, Player, RoundView } from "../../api/types";
import { Button, Centered, ConnectionDot, ErrorToast, Loading, PromptText } from "../../components/ui";
import { useAction } from "../../hooks/useAction";
import { useImposterGame } from "../../hooks/useImposterGame";
import { session } from "../../lib/session";
import { MODES, modeLabel } from "./modes";
import { ResultPanel } from "./Result";
import { type Action, isFinalSet, playerName, roundLabel } from "./state";
import { VotingPrompt } from "./VotingPrompt";
import { Countdown, TimeLeft, secondsLeft, useNow } from "./Timers";

const UNKNOWN_PLAYER = "unknown-player";
/** The longest answer the server accepts. */
const MAX_ANSWER_CHARS = 200;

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
    const choices = round.choices.length > 0 ? round.choices : game.settings.modes;
    body = (
      <div className="stack">
        <div className="row spread">
          <p className="label">{roundLabel(game, round)}</p>
          <TimeLeft deadline={round.deadline} now={now} total={game.settings.choose_seconds} />
        </div>
        {choosing ? (
          <>
            <h2>Your turn: pick the game</h2>
            <p className="muted small">
              Everyone answers this set's prompts this way, for up to three rounds. If time runs out, one is picked at
              random.
            </p>
            <ul className="mode-grid">
              {choices.map((mode) => (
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
              {choices.map((mode) => (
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
        <p className="label">{roundLabel(game, round)}</p>
        <Countdown answerAt={round.answer_at} now={now} mode={round.mode} />
      </div>
    );
  } else if (round.phase === "answering") {
    const ready = round.ready_ids.includes(playerId);
    const written = round.mode === "written";
    body = (
      <div className="stack">
        <div className="row spread">
          <p className="label">{roundLabel(game, round)}</p>
          <TimeLeft
            deadline={round.deadline}
            now={now}
            total={written ? game.settings.write_seconds : game.settings.read_seconds}
          />
        </div>
        {round.mode && <span className="mode-banner">{modeLabel(round.mode)}</span>}
        {round.assignment ? (
          <SecretCard assignment={round.assignment} mode={round.mode} />
        ) : (
          <Loading label="Getting your prompt…" />
        )}
        {written ? (
          <AnswerForm
            key={round.round_number}
            ready={ready}
            readyCount={round.ready_ids.length}
            total={round.total_players}
            pending={pending === "answer"}
            onSubmit={(text) => run("answer", () => api.submitAnswer(gameId, playerId, text))}
          />
        ) : ready ? (
          <p className="ready-note">
            You're ready. Waiting for the others ({round.ready_ids.length} / {round.total_players})…
          </p>
        ) : (
          <Button size="lg" onClick={() => run("ready", () => api.markReady(gameId, playerId))} pending={pending === "ready"}>
            I've read it: I'm ready
          </Button>
        )}
        <p className="muted small center">
          {written
            ? "When everyone has answered or time runs out, voting starts and everyone's answers are shown."
            : "When everyone's ready or time runs out, a countdown starts. On zero, everyone answers at once."}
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
        {round.result && <ResultPanel game={game} result={round.result} compact />}
        {round.deadline !== null && (
          <p className="muted center">
            {round.result?.ends_set
              ? isFinalSet(game, round.set_number + 1)
                ? "The final set"
                : "The next set"
              : "The next round"}{" "}
            starts in {secondsLeft(round.deadline, now)}s
          </p>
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
      ) : assignment.is_imposter && assignment.prompt ? (
        <>
          <span className="secret-title">You're the imposter</span>
          <span className="label">Your prompt</span>
          <span className="secret-prompt"><PromptText text={assignment.prompt} /></span>
          {display && <span className="secret-how">{display.bluff}</span>}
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
        <p className="label">{roundLabel(game, round)}</p>
        <TimeLeft deadline={round.deadline} now={now} total={game.settings.vote_seconds} />
      </div>
      <h2>Who's the imposter?</h2>
      <VotingPrompt game={game} round={round} />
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

/** A written round's answer box. The answer can be changed until writing ends. */
function AnswerForm({
  ready,
  readyCount,
  total,
  pending,
  onSubmit,
}: {
  ready: boolean;
  readyCount: number;
  total: number;
  pending: boolean;
  onSubmit: (text: string) => Promise<boolean>;
}) {
  const [text, setText] = useState("");
  const [sent, setSent] = useState<string | null>(null);
  const trimmed = text.trim();

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (await onSubmit(trimmed)) setSent(trimmed);
  };

  return (
    <form className="stack answer-form" onSubmit={submit}>
      <textarea
        value={text}
        onChange={(e) => setText(e.target.value)}
        maxLength={MAX_ANSWER_CHARS}
        rows={3}
        placeholder="Your answer"
        aria-label="Your answer"
      />
      {ready && (
        <p className="ready-note">
          Answer in ✓ Waiting for the others ({readyCount} / {total})…
        </p>
      )}
      <Button size="lg" type="submit" pending={pending} disabled={!trimmed || trimmed === sent}>
        {ready ? "Change answer" : "Submit answer"}
      </Button>
    </form>
  );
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
