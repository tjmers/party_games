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
  /** How long players get to read their question before the countdown. */
  read_seconds: number;
  /** How long voting stays open. */
  vote_seconds: number;
  /** How long the results stay up before the next round starts. */
  results_seconds: number;
}

export interface GameDetail {
  id: string;
  game_type: GameType;
  status: GameStatus;
  created_at: string;
  max_players: number;
  settings: ImposterSettings;
  players: Player[];
}

export interface Assignment {
  player_id: string;
  is_imposter: boolean;
  /** `null` for imposters. */
  prompt: string | null;
}

/** This player's vote: a selection until it is submitted. */
export interface OwnVote {
  target_id: string;
  submitted: boolean;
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

// Times are milliseconds since the Unix epoch on the server's clock.

export interface RoundView {
  round_number: number;
  phase: Phase;
  /**
   * When the current step ends: reading (answering, no `answer_at`), the
   * countdown and showing answers (answering with `answer_at`), voting, or
   * the results before the next round (`null` after the last round).
   */
  deadline: number | null;
  /** When everyone answers at once; `null` until the countdown starts. */
  answer_at: number | null;
  /** Players who have read their question. */
  ready_ids: string[];
  /** Submitted votes. */
  votes_cast: number;
  total_players: number;
  assignment: Assignment | null;
  own_vote: OwnVote | null;
  result: RoundResult | null;
}

/** Messages sent by both the player and TV WebSockets. Each also carries `server_time`. */
export type GameEvent = SocketMessage & { server_time?: number };

type SocketMessage =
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
  | { type: "round_started"; round_number: number; deadline: number | null; assignment?: Assignment }
  | { type: "player_ready"; round_number: number; player_id: string; ready: number; total: number }
  | { type: "countdown_started"; round_number: number; answer_at: number; voting_at: number }
  | { type: "voting_started"; round_number: number; deadline: number | null }
  | { type: "vote_cast"; round_number: number; voter_id: string; votes: number; total: number }
  | { type: "round_revealed"; result: RoundResult; next_round_at: number | null }
  | { type: "phase_changed"; round_number: number; phase: Phase }
  | { type: "game_ended" }
  | { type: "error"; error: string };
