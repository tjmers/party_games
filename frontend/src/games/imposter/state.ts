import type { GameDetail, GameEvent, OwnVote, RoundView } from "../../api/types";

/**
 * Socket events, plus `own_vote`: this player's vote from an API response.
 * Only the vote is taken from responses, since a response can arrive after a
 * socket event that already moved the round on.
 */
export type Action = GameEvent | { type: "own_vote"; round_number: number; own_vote: OwnVote | null };

/** Everything a screen knows about an imposter game, built from socket events. */
export interface ImposterState {
  game: GameDetail | null;
  round: RoundView | null;
  /** Who has voted in the current round. Complete on the TV; on a phone, only votes since connecting. */
  voterIds: string[];
  error: string | null;
}

export const initialState: ImposterState = {
  game: null,
  round: null,
  voterIds: [],
  error: null,
};

export function reduce(state: ImposterState, event: Action): ImposterState {
  switch (event.type) {
    case "own_vote":
      return withRound(state, event.round_number, (round) =>
        round.own_vote?.submitted ? round : { ...round, own_vote: event.own_vote },
      );

    case "snapshot":
      return {
        game: event.game,
        round: event.round,
        voterIds: event.voter_ids ?? [],
        error: null,
      };

    case "player_joined": {
      if (!state.game || state.game.players.some((p) => p.id === event.player.id)) return state;
      return { ...state, game: { ...state.game, players: [...state.game.players, event.player] } };
    }

    case "player_removed": {
      const gone = event.player.id;
      const next = state.game
        ? { ...state, game: { ...state.game, players: state.game.players.filter((p) => p.id !== gone) } }
        : state;
      if (!next.round || next.round.round_number !== event.round_number) return next;
      return {
        ...next,
        round: {
          ...next.round,
          ready_ids: event.ready_ids,
          votes_cast: event.voter_ids.length,
          total_players: event.total,
          // A vote for the removed player was deleted: this player can vote again.
          own_vote: next.round.own_vote?.target_id === gone ? null : next.round.own_vote,
        },
        voterIds: event.voter_ids,
      };
    }

    case "round_started":
      return {
        ...state,
        game: state.game && { ...state.game, status: "in_progress" },
        round: {
          round_number: event.round_number,
          phase: event.phase,
          set_number: event.set_number,
          round_in_set: event.round_in_set,
          chooser_id: event.chooser_id,
          choices: event.choices,
          mode: event.mode,
          prompt: null,
          answers: [],
          deadline: event.deadline,
          answer_at: null,
          ready_ids: [],
          votes_cast: 0,
          total_players: state.game?.players.length ?? 0,
          assignment: event.assignment ?? null,
          own_vote: null,
          result: null,
        },
        voterIds: [],
      };

    case "mode_chosen":
      return withRound(state, event.round_number, (round) => ({
        ...round,
        phase: "answering",
        choices: [],
        mode: event.mode,
        deadline: event.deadline,
        answer_at: null,
        assignment: event.assignment ?? round.assignment,
      }));

    case "player_ready":
      return withRound(state, event.round_number, (round) =>
        round.ready_ids.includes(event.player_id)
          ? round
          : { ...round, ready_ids: [...round.ready_ids, event.player_id], total_players: event.total },
      );

    case "countdown_started":
      return withRound(state, event.round_number, (round) => ({
        ...round,
        answer_at: event.answer_at,
        deadline: event.voting_at,
      }));

    case "voting_started":
      return withRound(state, event.round_number, (round) => ({
        ...round,
        phase: "voting",
        deadline: event.deadline,
        prompt: event.prompt,
        answers: event.answers,
      }));

    case "vote_cast": {
      const next = withRound(state, event.round_number, (round) => ({
        ...round,
        votes_cast: event.votes,
        total_players: event.total,
      }));
      if (next === state || next.voterIds.includes(event.voter_id)) return next;
      return { ...next, voterIds: [...next.voterIds, event.voter_id] };
    }

    case "round_revealed":
      return withRound(state, event.result.round_number, (round) => ({
        ...round,
        phase: "revealed",
        deadline: event.next_round_at,
        result: event.result,
      }));

    case "phase_changed":
      return withRound(state, event.round_number, (round) =>
        round.phase === event.phase ? round : { ...round, phase: event.phase },
      );

    case "game_ended":
      return { ...state, game: state.game && { ...state.game, status: "finished" } };

    case "error":
      return { ...state, error: event.error };
  }
}

/** Apply `update` to the current round, ignoring events for any other round. */
function withRound(
  state: ImposterState,
  roundNumber: number,
  update: (round: RoundView) => RoundView,
): ImposterState {
  if (!state.round || state.round.round_number !== roundNumber) return state;
  const round = update(state.round);
  return round === state.round ? state : { ...state, round };
}

/** The fewest players needed to start a round (mirrors the backend rule). */
export function minPlayers(game: GameDetail): number {
  return game.settings.num_imposters + 2;
}

/** Whether a set is the game's last, written one. */
export function isFinalSet(game: GameDetail, setNumber: number): boolean {
  return setNumber >= game.settings.num_sets;
}

/** "Set 2 of 4 · Round 1 of 3", or "Final set · Round 2 of 3". */
export function roundLabel(game: GameDetail, round: { set_number: number; round_in_set: number }): string {
  const set = isFinalSet(game, round.set_number) ? "Final set" : `Set ${round.set_number} of ${game.settings.num_sets}`;
  return `${set} · Round ${round.round_in_set} of ${ROUNDS_PER_SET}`;
}

/** The most rounds in a set (mirrors the backend). */
export const ROUNDS_PER_SET = 3;

export function playerName(game: GameDetail | null, id: string): string {
  return game?.players.find((p) => p.id === id)?.name ?? "?";
}
