import type { GameDetail, PlayerScore, RoundResult } from "../../api/types";
import { PromptText } from "../../components/ui";
import { modeLabel } from "./modes";
import { playerName } from "./state";

/** A round's reveal, followed by the set's summary when the round ended it. */
export function ResultPanel({ game, result, compact = false }: { game: GameDetail; result: RoundResult; compact?: boolean }) {
  return (
    <div className={`result ${compact ? "result-compact" : ""}`}>
      <RoundReveal game={game} result={result} />
      {result.ends_set && <SetSummary game={game} result={result} />}
    </div>
  );
}

/**
 * Who was voted out and whether they were an imposter, the prompt, and a
 * vote bar per player. Imposters are only marked once the set is over, so a
 * reveal mid-set never gives an uncaught imposter away.
 */
function RoundReveal({ game, result }: { game: GameDetail; result: RoundResult }) {
  const counts = new Map(result.tally.map((t) => [t.player_id, t.votes]));
  const rows = [...game.players]
    .map((p) => ({ player: p, votes: counts.get(p.id) ?? 0 }))
    .sort((a, b) => b.votes - a.votes || a.player.name.localeCompare(b.player.name));
  const max = Math.max(1, ...rows.map((r) => r.votes));
  const anImposter = game.settings.num_imposters > 1 ? "an imposter" : "the imposter";

  let verdict: string;
  let tone: string;
  if (result.voted_out === null) {
    verdict = result.tally.length === 0 ? "Nobody voted" : "It's a tie: nobody was voted out";
    tone = "verdict-neutral";
  } else if (result.voted_out_was_imposter) {
    verdict = `${playerName(game, result.voted_out)} was ${anImposter}!`;
    tone = "verdict-caught";
  } else {
    verdict = `${playerName(game, result.voted_out)} was not ${anImposter}`;
    tone = "verdict-escaped";
  }

  return (
    <>
      <div className={`verdict ${tone}`}>{verdict}</div>

      <p className="label">{modeLabel(result.mode)} · The prompt was</p>
      <p className="prompt">“<PromptText text={result.prompt} />”</p>

      <ul className="tally">
        {rows.map(({ player, votes }) => {
          const isImposter = result.imposter_ids.includes(player.id);
          return (
            <li key={player.id} className={isImposter ? "tally-imposter" : ""}>
              <span className="tally-name">
                {player.name}
                {isImposter && <span className="tag">imposter</span>}
              </span>
              <span className="tally-bar">
                <span style={{ width: `${(votes / max) * 100}%` }} />
              </span>
              <span className="tally-count">{votes}</span>
            </li>
          );
        })}
      </ul>
    </>
  );
}

/** The end of a set: any imposters who got away, and everyone's points so far. */
function SetSummary({ game, result }: { game: GameDetail; result: RoundResult }) {
  const escaped = result.imposter_ids.filter((id) => id !== result.voted_out).map((id) => playerName(game, id));
  const final = result.set_number >= game.settings.num_sets;
  const names = escaped.join(" & ");
  const several = escaped.length > 1;

  let escapedLine = null;
  if (escaped.length > 0) {
    escapedLine = result.voted_out_was_imposter
      ? `${names} ${several ? "were also imposters" : "was also an imposter"}, and got away!`
      : `The ${several ? "imposters were" : "imposter was"} ${names}, and they got away!`;
  }

  return (
    <section className="set-summary">
      <p className="label">{final ? "Final scores" : `End of set ${result.set_number}`}</p>
      {escapedLine && <p className="imposters">{escapedLine}</p>}
      {result.scores && <Scoreboard game={game} scores={result.scores} />}
    </section>
  );
}

const MIN_REM = 1;
const MAX_REM = 3.5;

/** Font size in rem for `points`: linear from the fewest points to the most. */
export function scoreSize(points: number, low: number, high: number): number {
  if (high === low) return (MIN_REM + MAX_REM) / 2;
  return MIN_REM + ((points - low) / (high - low)) * (MAX_REM - MIN_REM);
}

/** Everyone's points, most first, with names sized by points. */
function Scoreboard({ game, scores }: { game: GameDetail; scores: PlayerScore[] }) {
  const points = scores.map((s) => s.points);
  const low = Math.min(...points);
  const high = Math.max(...points);

  return (
    <ol className="scoreboard">
      {scores.map((s) => (
        <li key={s.player_id} style={{ fontSize: `${scoreSize(s.points, low, high)}rem` }}>
          <span className="score-name">{playerName(game, s.player_id)}</span>
          <span className="score-points">
            {s.points} pt{s.points === 1 ? "" : "s"}
          </span>
        </li>
      ))}
    </ol>
  );
}
