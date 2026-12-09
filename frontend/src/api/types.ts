// Mirrors the JSON shapes produced by the Rust API (see README).

export type GameType = "imposter";
export type GameStatus = "lobby" | "in_progress" | "finished";
export type Phase = "answering" | "voting" | "revealed";

export interface Player {
  id: string;
  game_id: string;
  name: string;
  created_at: string;
}

export interface ImposterSettings {
  num_imposters: number;
  /** The game finishes automatically once this many rounds are revealed. */
  num_rounds: number;
}

export interface GameDetail {
  id: string;
  game_type: GameType;
  status: GameStatus;
  created_at: string;
  settings: ImposterSettings;
  players: Player[];
}

export interface Assignment {
  player_id: string;
  is_imposter: boolean;
  /** `null` for imposters. */
  prompt: string | null;
}

export interface Vote {
  voter_id: string;
  target_id: string;
}

export interface VoteTally {
  player_id: string;
  votes: number;
}

export interface RoundResult {
  round_number: number;
  prompt: string;
  imposter_ids: string[];
  votes: Vote[];
  tally: VoteTally[];
  most_voted: string[];
  imposters_caught: boolean;
}

export interface RoundView {
  round_number: number;
  phase: Phase;
  votes_cast: number;
  total_players: number;
  assignment: Assignment | null;
  result: RoundResult | null;
}

/** Messages sent by both the player and TV WebSockets. */
export type GameEvent =
  | {
      type: "snapshot";
      game: GameDetail;
      round: RoundView | null;
      /** TV only. */
      viewer?: "tv";
      /** TV only: who has voted in the current round. */
      voter_ids?: string[];
    }
  | { type: "player_joined"; player: Player }
  | { type: "round_started"; round_number: number; assignment?: Assignment }
  | { type: "voting_started"; round_number: number }
  | { type: "vote_cast"; round_number: number; voter_id: string; votes: number; total: number }
  | { type: "round_revealed"; result: RoundResult }
  | { type: "phase_changed"; round_number: number; phase: Phase }
  | { type: "game_ended" }
  | { type: "error"; error: string };
