import { useState, type FormEvent } from "react";
import { useNavigate } from "react-router-dom";
import { api } from "../api/client";
import { Button, ErrorToast } from "../components/ui";
import { useAction } from "../hooks/useAction";
import { parseGameId } from "../lib/session";

const MAX_IMPOSTERS = 10;
const MAX_ROUNDS = 50;

export default function Home() {
  const navigate = useNavigate();
  const [imposters, setImposters] = useState(1);
  const [rounds, setRounds] = useState(5);
  const [code, setCode] = useState("");
  const { run, pending, error, clearError } = useAction();

  const host = () =>
    run("host", async () => {
      const game = await api.createImposterGame(imposters, rounds);
      navigate(`/tv/${game.id}`);
    });

  const join = (e: FormEvent) => {
    e.preventDefault();
    const id = parseGameId(code);
    if (id) navigate(`/join/${encodeURIComponent(id)}`);
  };

  return (
    <main className="page home">
      <header className="hero">
        <h1 className="logo">Imposter</h1>
        <p className="muted">
          Everyone gets the same yes/no question, except the imposters. Answer with a thumbs up or
          down, then vote out whoever is bluffing.
        </p>
      </header>

      <section className="card">
        <h2>Host a game</h2>
        <p className="muted small">Open this on the TV or laptop everyone can see.</p>
        <div className="stepper" aria-label="Number of imposters">
          <span>Imposters</span>
          <Button variant="secondary" onClick={() => setImposters((n) => Math.max(1, n - 1))} disabled={imposters <= 1} aria-label="Fewer imposters">
            −
          </Button>
          <strong className="stepper-value">{imposters}</strong>
          <Button variant="secondary" onClick={() => setImposters((n) => Math.min(MAX_IMPOSTERS, n + 1))} disabled={imposters >= MAX_IMPOSTERS} aria-label="More imposters">
            +
          </Button>
        </div>
        <div className="stepper" aria-label="Number of rounds">
          <span>Rounds</span>
          <Button variant="secondary" onClick={() => setRounds((n) => Math.max(1, n - 1))} disabled={rounds <= 1} aria-label="Fewer rounds">
            −
          </Button>
          <strong className="stepper-value">{rounds}</strong>
          <Button variant="secondary" onClick={() => setRounds((n) => Math.min(MAX_ROUNDS, n + 1))} disabled={rounds >= MAX_ROUNDS} aria-label="More rounds">
            +
          </Button>
        </div>
        <p className="muted small">Needs at least {imposters + 2} players.</p>
        <Button size="lg" onClick={host} pending={pending === "host"}>
          Create game
        </Button>
      </section>

      <section className="card">
        <h2>Join a game</h2>
        <p className="muted small">Scan the QR code on the TV, or paste the join link here.</p>
        <form onSubmit={join} className="row">
          <input value={code} onChange={(e) => setCode(e.target.value)} placeholder="Join link or game ID" aria-label="Join link or game ID" />
          <Button type="submit" disabled={!code.trim()}>
            Join
          </Button>
        </form>
      </section>

      <ErrorToast message={error} onClose={clearError} />
    </main>
  );
}
