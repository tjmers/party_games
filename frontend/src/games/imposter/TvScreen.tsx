import { QRCodeSVG } from "qrcode.react";
import { Link, useParams } from "react-router-dom";
import { ApiError, api, socketPaths } from "../../api/client";
import type { GameDetail } from "../../api/types";
import { Button, Centered, ConnectionDot, ErrorToast, Loading } from "../../components/ui";
import { useAction } from "../../hooks/useAction";
import { useImposterGame } from "../../hooks/useImposterGame";
import { MODES, modeLabel } from "./modes";
import { ResultPanel } from "./Result";
import { isFinalSet, minPlayers, playerName, roundLabel } from "./state";
import { VotingPrompt } from "./VotingPrompt";
import { Countdown, TimeLeft, secondsLeft, useNow } from "./Timers";

/** The shared screen. Uses the TV socket, which never carries secrets. */
export default function TvScreen() {
  const { gameId = "" } = useParams();
  const { state, connected, fatal, serverNow } = useImposterGame(socketPaths.tv(gameId), () => checkGame(gameId));
  const { run, pending, error, clearError } = useAction();
  const now = useNow(serverNow);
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
            <p className="label">{roundLabel(game, round)} results</p>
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
  } else if (round.phase === "choosing") {
    body = (
      <div className="stack center">
        <p className="label">{roundLabel(game, round)}</p>
        <h1 className="huge">{round.chooser_id ? playerName(game, round.chooser_id) : "Someone"} is picking the game</h1>
        <p className="lead">Check your phone if it's you! The game is played for up to three rounds.</p>
        <TimeLeft deadline={round.deadline} now={now} total={game.settings.choose_seconds} />
        <ul className="mode-grid">
          {(round.choices.length > 0 ? round.choices : game.settings.modes).map((mode) => (
            <li key={mode} className="mode-option card">
              <span className="mode-emoji" aria-hidden>{MODES[mode].emoji}</span>
              <strong>{MODES[mode].name}</strong>
            </li>
          ))}
        </ul>
      </div>
    );
  } else if (round.phase === "answering" && round.answer_at !== null) {
    body = (
      <Centered>
        <p className="label">{roundLabel(game, round)}</p>
        <Countdown answerAt={round.answer_at} now={now} mode={round.mode} />
      </Centered>
    );
  } else if (round.phase === "answering") {
    const written = round.mode === "written";
    body = (
      <div className="stack center">
        <p className="label">{roundLabel(game, round)}</p>
        {round.mode && <span className="mode-banner">{modeLabel(round.mode)}</span>}
        <h1 className="huge">{written ? "Write your answer on your phone" : "Check your phone"}</h1>
        <p className="lead">
          {written ? (
            "Everyone's answers are shown when voting starts. The imposter's prompt is a little different!"
          ) : (
            <>
              Read your prompt and press ready. Then on the countdown, everyone answers at once
              {round.mode ? `: ${MODES[round.mode].how.replace(/\.$/, "").toLowerCase()}` : ""}.
            </>
          )}
        </p>
        <TimeLeft
          deadline={round.deadline}
          now={now}
          total={written ? game.settings.write_seconds : game.settings.read_seconds}
        />
        <ul className="player-grid">
          {game.players.map((p) => {
            const ready = round.ready_ids.includes(p.id);
            return (
              <li key={p.id} className={ready ? "voted" : ""}>
                <span className="check" aria-hidden>{ready ? "✓" : "…"}</span>
                {p.name}
              </li>
            );
          })}
        </ul>
        <p className="muted">
          {round.ready_ids.length} / {round.total_players} {written ? "answered" : "ready"}
        </p>
      </div>
    );
  } else if (round.phase === "voting") {
    body = (
      <div className="stack center">
        <p className="label">{roundLabel(game, round)}</p>
        <h1 className="huge">Who's the imposter?</h1>
        <VotingPrompt game={game} round={round} />
        <p className="lead">Vote on your phone</p>
        <TimeLeft deadline={round.deadline} now={now} total={game.settings.vote_seconds} />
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
        <p className="label">{roundLabel(game, round)} results</p>
        {round.result && <ResultPanel game={game} result={round.result} />}
        {round.deadline !== null && (
          <div className="row center">
            <p className="lead">
              {round.result?.ends_set
                ? isFinalSet(game, round.set_number + 1)
                  ? "The final set"
                  : "The next set"
                : "The next round"}{" "}
              starts in {secondsLeft(round.deadline, now)}s
            </p>
            <Button variant="secondary" onClick={act("start", () => api.startRound(gameId))} pending={pending === "start"}>
              Start now
            </Button>
          </div>
        )}
      </div>
    );
  }

  return (
    <main className="page tv">
      <header className="topbar">
        <span className="logo small">Imposter</span>
        <span className="muted small">
          {game.players.length} players · {game.settings.num_imposters} imposter{game.settings.num_imposters > 1 ? "s" : ""} · {game.settings.num_sets} set{game.settings.num_sets > 1 ? "s" : ""} · {game.settings.read_seconds}s to read · {game.settings.vote_seconds}s to vote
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
  const full = game.players.length >= game.max_players;
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(location.hostname);

  return (
    <div className="lobby">
      <section className="join-panel">
        <h1>{full ? "Lobby full" : "Scan to join"}</h1>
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
        <h2>Players ({game.players.length}/{game.max_players})</h2>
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
          {missing > 0 ? `Need ${missing} more player${missing > 1 ? "s" : ""}` : "Start game"}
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
