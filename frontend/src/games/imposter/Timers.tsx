import { useEffect, useState } from "react";
import type { Mode } from "../../api/types";
import { MODES } from "./modes";

const TICK_MS = 50;

/** The server's time, re-rendering every tick. */
export function useNow(serverNow: () => number): number {
  const [now, setNow] = useState(serverNow);
  useEffect(() => {
    const id = setInterval(() => setNow(serverNow()), TICK_MS);
    return () => clearInterval(id);
  }, [serverNow]);
  return now;
}

/** Whole seconds until `deadline`, never negative. */
export function secondsLeft(deadline: number, now: number): number {
  return Math.max(0, Math.ceil((deadline - now) / 1000));
}

/** "0:42" with a bar draining towards the deadline. */
export function TimeLeft({ deadline, now, total }: { deadline: number | null; now: number; total: number }) {
  if (deadline === null) return null;
  const left = secondsLeft(deadline, now);
  const fraction = Math.min(1, Math.max(0, (deadline - now) / (total * 1000)));
  return (
    <div className={`time-left ${left <= 5 ? "time-left-low" : ""}`} role="timer" aria-label={`${left} seconds left`}>
      <span className="time-left-text">
        {Math.floor(left / 60)}:{String(left % 60).padStart(2, "0")}
      </span>
      <span className="time-left-bar">
        <span style={{ width: `${fraction * 100}%` }} />
      </span>
    </div>
  );
}

/**
 * 3, 2, 1, then everyone shows their answer at `answerAt`, in the round's
 * mode. Every screen runs off the same server timestamp, so they all hit
 * zero together.
 */
export function Countdown({ answerAt, now, mode }: { answerAt: number; now: number; mode: Mode | null }) {
  const display = mode ? MODES[mode] : null;
  const left = secondsLeft(answerAt, now);
  if (left > 0) {
    return (
      <div className="countdown">
        <p className="label">Get ready to answer</p>
        <span key={left} className="countdown-number">
          {left}
        </span>
      </div>
    );
  }
  return (
    <div className="countdown">
      <span className="countdown-go" aria-hidden>
        {display?.emoji ?? "👀"}
      </span>
      <p className="countdown-now">{display?.go ?? "Show your answer now!"}</p>
    </div>
  );
}
