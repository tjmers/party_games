import type { GameDetail, RoundResult } from "../../api/types";
import { PromptText } from "../../components/ui";
import { modeLabel } from "./modes";
import { playerName } from "./state";

/** The reveal: mode, prompt, imposters, verdict and a vote bar per player. */
export function ResultPanel({ game, result, compact = false }: { game: GameDetail; result: RoundResult; compact?: boolean }) {
  const counts = new Map(result.tally.map((t) => [t.player_id, t.votes]));
  const rows = [...game.players]
    .map((p) => ({ player: p, votes: counts.get(p.id) ?? 0 }))
    .sort((a, b) => b.votes - a.votes || a.player.name.localeCompare(b.player.name));
  const max = Math.max(1, ...rows.map((r) => r.votes));
  const imposters = result.imposter_ids.map((id) => playerName(game, id));
  const tie = result.most_voted.length > 1;

  return (
    <div className={`result ${compact ? "result-compact" : ""}`}>
      <div className={`verdict ${result.imposters_caught ? "verdict-caught" : "verdict-escaped"}`}>
        {result.imposters_caught ? "Imposter caught!" : tie ? "It's a tie: the imposter got away!" : "The imposter got away!"}
      </div>

      <p className="label">{modeLabel(result.mode)} · The prompt was</p>
      <p className="prompt">“<PromptText text={result.prompt} />”</p>

      <p className="label">{imposters.length === 1 ? "The imposter was" : "The imposters were"}</p>
      <p className="imposters">{imposters.join(" & ")}</p>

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
    </div>
  );
}
