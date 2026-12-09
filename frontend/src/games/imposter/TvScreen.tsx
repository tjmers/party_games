import { QRCodeSVG } from "qrcode.react";
import { Link, useParams } from "react-router-dom";
import { ApiError, api, socketPaths } from "../../api/client";
import type { GameDetail } from "../../api/types";
import { Button, Centered, ConnectionDot, ErrorToast, Loading } from "../../components/ui";
import { useAction } from "../../hooks/useAction";
import { useImposterGame } from "../../hooks/useImposterGame";
import { ResultPanel } from "./Result";
import { isLastRound, minPlayers, roundLabel } from "./state";

/** The shared screen. Uses the TV socket, which never carries secrets. */
export default function TvScreen() {
  const { gameId = "" } = useParams();
  const { state, connected, fatal } = useImposterGame(socketPaths.tv(gameId), () => checkGame(gameId));
  const { run, pending, error, clearError } = useAction();
  const { game, round, voterIds } = state;

  if (fatal)
    return (
      <Centered>
        <h1>{fatal}</h1>
        <Link to="/">Back home</Link>
      </Centered>
    );
  if (!game) return <Loading />;

  const act = (name: string, action: () => Promise<unknown>) => () => run(name, action);
  const finished = game.status === "finished";

  let body;
  if (finished) {
    body = (
      <div className="stack center">
        <h1 className="huge">Game over</h1>
        {round?.result && (
          <>
            <p className="label">{roundLabel(game, round.round_number)} results</p>
            <ResultPanel game={game} result={round.result} />
          </>
        )}
        <p className="muted">Thanks for playing!</p>
        <Link className="btn btn-primary btn-lg" to="/">
          New game
        </Link>
      </div>
    );
  } else if (!round) {
    body = <Lobby game={game} onStart={act("start", () => api.startRound(gameId))} starting={pending === "start"} />;
  } else if (round.phase === "answering") {
    body = (
      <Centered>
        <p className="label">{roundLabel(game, round.round_number)}</p>
        <h1 className="huge">Check your phone</h1>
        <p className="lead">
          Read your question, then on the count of three everyone answer with a{" "}
          <span className="thumbs">👍</span> or <span className="thumbs">👎</span>
        </p>
        <Button size="lg" onClick={act("voting", () => api.startVoting(gameId))} pending={pending === "voting"}>
          Everyone's answered: start voting
        </Button>
      </Centered>
    );
  } else if (round.phase === "voting") {
    body = (
      <div className="stack center">
        <p className="label">{roundLabel(game, round.round_number)}</p>
        <h1 className="huge">Who's the imposter?</h1>
        <p className="lead">Vote on your phone</p>
        <ul className="player-grid">
          {game.players.map((p) => {
            const voted = voterIds.includes(p.id);
            return (
              <li key={p.id} className={voted ? "voted" : ""}>
                <span className="check" aria-hidden>{voted ? "✓" : "…"}</span>
                {p.name}
              </li>
            );
          })}
        </ul>
        <p className="muted">
          {round.votes_cast} / {round.total_players} voted
        </p>
        <Button variant="secondary" onClick={act("reveal", () => api.reveal(gameId))} pending={pending === "reveal"}>
          Reveal now
        </Button>
      </div>
    );
  } else {
    body = (
      <div className="stack center">
        <p className="label">{roundLabel(game, round.round_number)} results</p>
        {round.result && <ResultPanel game={game} result={round.result} />}
        {!isLastRound(game, round.round_number) && (
          <Button size="lg" onClick={act("start", () => api.startRound(gameId))} pending={pending === "start"}>
            Next round
          </Button>
        )}
      </div>
    );
  }

  return (
    <main className="page tv">
      <header className="topbar">
        <span className="logo small">Imposter</span>
        <span className="muted small">
          {game.players.length} players · {game.settings.num_imposters} imposter{game.settings.num_imposters > 1 ? "s" : ""} · {game.settings.num_rounds} round{game.settings.num_rounds > 1 ? "s" : ""}
        </span>
        {!finished && <ConnectionDot connected={connected} />}
      </header>
      {body}
      <ErrorToast message={error} onClose={clearError} />
    </main>
  );
}

function Lobby({ game, onStart, starting }: { game: GameDetail; onStart: () => void; starting: boolean }) {
  const joinUrl = `${location.origin}/join/${encodeURIComponent(game.id)}`;
  const needed = minPlayers(game);
  const missing = Math.max(0, needed - game.players.length);
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(location.hostname);

  return (
    <div className="lobby">
      <section className="join-panel">
        <h1>Scan to join</h1>
        <div className="qr">
          <QRCodeSVG value={joinUrl} size={280} marginSize={2} />
        </div>
        <p className="join-url">{joinUrl}</p>
        {local && (
          <p className="warning">
            Phones can't reach <code>{location.hostname}</code>. Open this page with this computer's
            network address (e.g. <code>http://192.168.x.x{location.port ? `:${location.port}` : ""}</code>) so the QR code works.
          </p>
        )}
      </section>
      <section className="players-panel">
        <h2>Players ({game.players.length})</h2>
        {game.players.length === 0 ? (
          <p className="muted">Waiting for players…</p>
        ) : (
          <ul className="player-grid">
            {game.players.map((p) => (
              <li key={p.id} className="pop">
                {p.name}
              </li>
            ))}
          </ul>
        )}
        <Button size="lg" onClick={onStart} pending={starting} disabled={missing > 0}>
          {missing > 0 ? `Need ${missing} more player${missing > 1 ? "s" : ""}` : "Start round"}
        </Button>
      </section>
    </div>
  );
}

export async function checkGame(gameId: string): Promise<string | null> {
  try {
    const game = await api.getGame(gameId);
    return game.game_type === "imposter" ? null : "That isn't an imposter game.";
  } catch (e) {
    return e instanceof ApiError && e.status === 404 ? "Game not found" : null;
  }
}
