import type { GameDetail, RoundView } from "../../api/types";
import { PromptText } from "../../components/ui";
import { playerName } from "./state";

/** Shown while voting: the prompt the innocents got, and in written rounds everyone's answers. */
export function VotingPrompt({ game, round }: { game: GameDetail; round: RoundView }) {
  return (
    <div className="voting-prompt">
      {round.prompt && (
        <>
          <p className="label">The prompt was</p>
          <p className="prompt">“<PromptText text={round.prompt} />”</p>
        </>
      )}
      {round.answers.length > 0 && (
        <ul className="answers">
          {round.answers.map((a) => (
            <li key={a.player_id}>
              <span className="answer-name">{playerName(game, a.player_id)}</span>
              <span className="answer-text">{a.text}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
