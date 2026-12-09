import { useEffect, useState, type FormEvent } from "react";
import { useNavigate } from "react-router-dom";
import { api } from "../api/client";
import type { Mode, ModeInfo } from "../api/types";
import { MODES } from "../games/imposter/modes";
import { Button, ErrorToast } from "../components/ui";
import { useAction } from "../hooks/useAction";
import { parseGameId } from "../lib/session";

const MAX_IMPOSTERS = 10;
const MAX_ROUNDS = 50;
// The server allows 3–300 seconds for each timer.
const TIMER_STEP = 5;
const MIN_TIMER = 5;
const MAX_TIMER = 180;

export default function Home() {
  const navigate = useNavigate();
  const [imposters, setImposters] = useState(1);
  const [rounds, setRounds] = useState(5);
  const [modes, setModes] = useState<ModeInfo[] | null>(null);
  const [enabled, setEnabled] = useState<Mode[]>([]);
  const [chooseSeconds, setChooseSeconds] = useState(15);
  const [readSeconds, setReadSeconds] = useState(20);
  const [voteSeconds, setVoteSeconds] = useState(30);
  const [resultsSeconds, setResultsSeconds] = useState(15);
  const [code, setCode] = useState("");
  const { run, pending, error, clearError } = useAction();

  useEffect(() => {
    let cancelled = false;
    api
      .listModes()
      .then((list) => {
        if (cancelled) return;
        setModes(list);
        setEnabled(list.filter((m) => m.enabled_by_default).map((m) => m.id));
      })
      // Without the list, the game gets the server's default modes.
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  const toggleMode = (mode: Mode) =>
    setEnabled((current) =>
      current.includes(mode) ? current.filter((m) => m !== mode) : [...current, mode],
    );

  const host = () =>
    run("host", async () => {
      const game = await api.createImposterGame({
        num_imposters: imposters,
        num_rounds: rounds,
        modes: modes ? enabled : undefined,
        choose_seconds: chooseSeconds,
        read_seconds: readSeconds,
        vote_seconds: voteSeconds,
        results_seconds: resultsSeconds,
      });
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
          Everyone gets the same prompt, except the imposters. Answer it all at once by raising a
          hand, pointing, holding up fingers, grabbing something or acting it out, then vote out
          whoever is bluffing.
        </p>
      </header>

      <section className="card">
        <h2>Host a game</h2>
        <p className="muted small">Open this on the TV or laptop everyone can see.</p>
        <Stepper label="Imposters" value={imposters} onChange={setImposters} min={1} max={MAX_IMPOSTERS} />
        <Stepper label="Rounds" value={rounds} onChange={setRounds} min={1} max={MAX_ROUNDS} />
        {modes && (
          <div className="mode-picker" role="group" aria-label="Game modes">
            <span>Game modes</span>
            <div className="mode-chips">
              {modes.map((m) => {
                const on = enabled.includes(m.id);
                return (
                  <button
                    key={m.id}
                    type="button"
                    className={`mode-chip ${on ? "mode-chip-on" : ""}`}
                    aria-pressed={on}
                    onClick={() => toggleMode(m.id)}
                  >
                    <span aria-hidden>{MODES[m.id]?.emoji}</span> {MODES[m.id]?.name ?? m.name}
                  </button>
                );
              })}
            </div>
            <p className="muted small">
              {enabled.length > 1
                ? "Before each round, a player takes a turn picking the mode."
                : enabled.length === 1
                  ? "Every round uses this mode."
                  : "Pick at least one mode."}
            </p>
          </div>
        )}
        {enabled.length > 1 && (
          <Stepper label="Time to pick the mode" value={chooseSeconds} onChange={setChooseSeconds} min={MIN_TIMER} max={MAX_TIMER} step={TIMER_STEP} unit="s" />
        )}
        <Stepper label="Time to read" value={readSeconds} onChange={setReadSeconds} min={MIN_TIMER} max={MAX_TIMER} step={TIMER_STEP} unit="s" />
        <Stepper label="Time to vote" value={voteSeconds} onChange={setVoteSeconds} min={MIN_TIMER} max={MAX_TIMER} step={TIMER_STEP} unit="s" />
        <Stepper label="Results before next round" value={resultsSeconds} onChange={setResultsSeconds} min={MIN_TIMER} max={MAX_TIMER} step={TIMER_STEP} unit="s" />
        <p className="muted small">Needs at least {imposters + 2} players.</p>
        <Button size="lg" onClick={host} pending={pending === "host"} disabled={modes !== null && enabled.length === 0}>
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

function Stepper({
  label,
  value,
  onChange,
  min,
  max,
  step = 1,
  unit = "",
}: {
  label: string;
  value: number;
  onChange: (value: number) => void;
  min: number;
  max: number;
  step?: number;
  unit?: string;
}) {
  return (
    <div className="stepper" role="group" aria-label={label}>
      <span>{label}</span>
      <Button variant="secondary" onClick={() => onChange(Math.max(min, value - step))} disabled={value <= min} aria-label={`Less: ${label}`}>
        −
      </Button>
      <strong className="stepper-value">
        {value}
        {unit}
      </strong>
      <Button variant="secondary" onClick={() => onChange(Math.min(max, value + step))} disabled={value >= max} aria-label={`More: ${label}`}>
        +
      </Button>
    </div>
  );
}
