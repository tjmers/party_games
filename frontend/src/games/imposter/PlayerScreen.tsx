import { useState } from "react";
import { Link, Navigate, useParams } from "react-router-dom";
import { ApiError, api, socketPaths } from "../../api/client";
import type { Assignment, GameDetail, Player, RoundView } from "../../api/types";
import { Button, Centered, ConnectionDot, ErrorToast, Loading } from "../../components/ui";
import { useAction } from "../../hooks/useAction";
import { useImposterGame } from "../../hooks/useImposterGame";
import { session } from "../../lib/session";
import { ResultPanel } from "./Result";
import { isLastRound, minPlayers, roundLabel } from "./state";

const UNKNOWN_PLAYER = "unknown-player";

/** A player's phone. Uses the player socket, which carries this player's secret assignment. */
export default function PlayerScreen() {
  const { gameId = "" } = useParams();
  const playerId = session.playerId(gameId);
  const path = playerId ? socketPaths.player(gameId, playerId) : null;
  const { state, connected, fatal } = useImposterGame(path, () => checkPlayer(gameId, playerId));
  const { run, pending, error, clearError } = useAction();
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
  const act = (name: string, action: () => Promise<unknown>) => () => run(name, action);

  let body;
  if (game.status === "finished") {
    body = (
      <div className="stack">
        <h1 className="center">Game over</h1>
        {round?.result && <MyOutcome gameId={gameId} round={round} playerId={playerId} />}
        {round?.result && <ResultPanel game={game} result={round.result} compact />}
        <p className="muted center">Thanks for playing!</p>
        <Link className="btn btn-primary btn-lg" to="/">
          Home
        </Link>
      </div>
    );
  } else if (!round) {
    const missing = Math.max(0, minPlayers(game) - game.players.length);
    body = (
      <div className="stack">
        <h2>You're in!</h2>
        <p className="muted">Waiting for everyone to join. Watch the TV.</p>
        <ul className="name-list">
          {game.players.map((p) => (
            <li key={p.id} className={p.id === playerId ? "me" : ""}>
              {p.name}
            </li>
          ))}
        </ul>
        <Button size="lg" onClick={act("start", () => api.startRound(gameId))} pending={pending === "start"} disabled={missing > 0}>
          {missing > 0 ? `Need ${missing} more player${missing > 1 ? "s" : ""}` : "Start round"}
        </Button>
      </div>
    );
  } else if (round.phase === "answering") {
    body = (
      <div className="stack">
        <p className="label">{roundLabel(game, round.round_number)}</p>
        {round.assignment ? <SecretCard assignment={round.assignment} /> : <Loading label="Getting your question…" />}
        <p className="muted small center">
          On the count of three, everyone answers with 👍 or 👎.
        </p>
        <Button variant="secondary" onClick={act("voting", () => api.startVoting(gameId))} pending={pending === "voting"}>
          Everyone's answered: start voting
        </Button>
      </div>
    );
  } else if (round.phase === "voting") {
    body = (
      <Voting
        gameId={gameId}
        game={game}
        round={round}
        playerId={playerId}
        run={run}
        pending={pending}
      />
    );
  } else {
    body = (
      <div className="stack">
        {round.result && <MyOutcome gameId={gameId} round={round} playerId={playerId} />}
        {round.result && <ResultPanel game={game} result={round.result} compact />}
        {!isLastRound(game, round.round_number) && (
          <Button size="lg" onClick={act("start", () => api.startRound(gameId))} pending={pending === "start"}>
            Next round
          </Button>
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

/** Press and hold to see your question (or that you're the imposter), so neighbours can't peek. */
function SecretCard({ assignment }: { assignment: Assignment }) {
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
          <span>Press and hold to see your question</span>
        </>
      ) : assignment.is_imposter ? (
        <>
          <span className="secret-title">You're the imposter</span>
          <span>You don't get a question. Watch the others and bluff your answer!</span>
        </>
      ) : (
        <>
          <span className="label">Your question</span>
          <span className="secret-title">{assignment.prompt}</span>
        </>
      )}
    </button>
  );
}

function Voting({
  gameId,
  game,
  round,
  playerId,
  run,
  pending,
}: {
  gameId: string;
  game: GameDetail;
  round: RoundView;
  playerId: string;
  run: (name: string, action: () => Promise<unknown>) => Promise<boolean>;
  pending: string | null;
}) {
  const [vote, setVote] = useState(() => session.vote(gameId, round.round_number));
  const cast = (target: Player) =>
    run(`vote:${target.id}`, async () => {
      await api.castVote(gameId, playerId, target.id);
      session.setVote(gameId, round.round_number, target.id);
      setVote(target.id);
    });

  return (
    <div className="stack">
      <p className="label">{roundLabel(game, round.round_number)}</p>
      <h2>Who's the imposter?</h2>
      <p className="muted small">{vote ? "Tap someone else to change your vote." : "Tap a player to vote."}</p>
      <ul className="vote-list">
        {game.players
          .filter((p) => p.id !== playerId)
          .map((p) => (
            <li key={p.id}>
              <Button
                variant={vote === p.id ? "primary" : "secondary"}
                size="lg"
                className="vote-btn"
                onClick={() => cast(p)}
                pending={pending === `vote:${p.id}`}
                disabled={pending !== null && pending !== `vote:${p.id}`}
                aria-pressed={vote === p.id}
              >
                {p.name}
                {vote === p.id && <span className="tag">your vote</span>}
              </Button>
            </li>
          ))}
      </ul>
      <p className="muted small center">
        {round.votes_cast} / {round.total_players} voted
      </p>
    </div>
  );
}

function MyOutcome({ gameId, round, playerId }: { gameId: string; round: RoundView; playerId: string }) {
  const result = round.result!;
  const wasImposter = result.imposter_ids.includes(playerId);
  const myVote = result.votes.find((v) => v.voter_id === playerId)?.target_id ?? session.vote(gameId, round.round_number);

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
