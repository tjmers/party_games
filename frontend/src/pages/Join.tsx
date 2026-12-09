import { useEffect, useState, type FormEvent } from "react";
import { Link, Navigate, useNavigate, useParams } from "react-router-dom";
import { ApiError, api } from "../api/client";
import type { GameDetail } from "../api/types";
import { Button, Centered, ErrorToast, Loading } from "../components/ui";
import { useAction } from "../hooks/useAction";
import { session } from "../lib/session";

const MAX_NAME_LEN = 32;

export default function Join() {
  const { gameId = "" } = useParams();
  const navigate = useNavigate();
  const [game, setGame] = useState<GameDetail | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [name, setName] = useState("");
  const { run, pending, error, clearError } = useAction();
  const existing = session.playerId(gameId);

  useEffect(() => {
    if (existing) return;
    api.getGame(gameId).then(setGame, (e) =>
      setLoadError(e instanceof ApiError && e.status === 404 ? "That game doesn't exist." : e.message),
    );
  }, [gameId, existing]);

  if (existing) return <Navigate to={`/play/${encodeURIComponent(gameId)}`} replace />;

  if (loadError)
    return (
      <Centered>
        <h1>Can't join</h1>
        <p className="muted">{loadError}</p>
        <Link to="/">Back home</Link>
      </Centered>
    );
  if (!game) return <Loading label="Finding game…" />;
  if (game.status !== "lobby")
    return (
      <Centered>
        <h1>Too late!</h1>
        <p className="muted">
          This game has {game.status === "finished" ? "finished" : "already started"}. Players can
          only join from the lobby.
        </p>
        <Link to="/">Back home</Link>
      </Centered>
    );

  if (game.players.length >= game.max_players)
    return (
      <Centered>
        <h1>Lobby full</h1>
        <p className="muted">This game has reached its {game.max_players}-player limit.</p>
        <Link to="/">Back home</Link>
      </Centered>
    );

  const submit = (e: FormEvent) => {
    e.preventDefault();
    run("join", async () => {
      const player = await api.joinGame(gameId, name.trim());
      session.setPlayerId(gameId, player.id);
      navigate(`/play/${encodeURIComponent(gameId)}`, { replace: true });
    });
  };

  return (
    <main className="page narrow">
      <h1 className="logo">Imposter</h1>
      <form className="card" onSubmit={submit}>
        <h2>What's your name?</h2>
        <input
          autoFocus
          value={name}
          maxLength={MAX_NAME_LEN}
          onChange={(e) => setName(e.target.value)}
          placeholder="Your name"
          aria-label="Your name"
          autoComplete="nickname"
        />
        <Button type="submit" size="lg" pending={pending === "join"} disabled={!name.trim()}>
          Join game
        </Button>
        {game.players.length > 0 && (
          <p className="muted small">Already here: {game.players.map((p) => p.name).join(", ")}</p>
        )}
      </form>
      <ErrorToast message={error} onClose={clearError} />
    </main>
  );
}
