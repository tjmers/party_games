// Mirrors the JSON shapes produced by the Rust API (see README).

export type GameType = "imposter";
export type GameStatus = "lobby" | "in_progress" | "finished";
export type Phase = "choosing" | "answering" | "voting" | "revealed";
/** How players answer a round's prompt. `written` is only ever the last set's. */
export type Mode = "raise_hand" | "point" | "fingers" | "object" | "emote" | "written";

/** A mode from `GET /imposter/modes`. */
export interface ModeInfo {
  id: Mode;
  name: string;
  enabled_by_default: boolean;
}

export interface Player {
  id: string;
  game_id: string;
  name: string;
  created_at: string;
}

export interface ImposterSettings {
  num_imposters: number;
  /**
   * How many sets the game has. A set is up to three rounds of one mode with
   * the same imposters; the last set is always written.
   */
  num_sets: number;
  /** The modes sets can be played in (never `written`). Omit when creating to use the defaults. */
  modes: Mode[];
  /** How long the chooser gets to pick the round's mode. */
  choose_seconds: number;
  /** How long players get to read their question before the countdown. */
  read_seconds: number;
  /** How long voting stays open. */
  vote_seconds: number;
  /** How long the results stay up before the next round starts. */
  results_seconds: number;
  /** How long players get to write an answer in the written set. */
  write_seconds: number;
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
  /** `null` for imposters, except in written rounds, where they get a similar prompt. */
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

/** A player's answer in a written round. */
export interface Answer {
  player_id: string;
  text: string;
}

export interface PlayerScore {
  player_id: string;
  points: number;
}

export interface RoundResult {
  round_number: number;
  set_number: number;
  round_in_set: number;
  mode: Mode;
  /** The innocents' prompt. */
  prompt: string;
  votes: Vote[];
  tally: VoteTally[];
  /** The one player with the most votes; `null` on a tie or with no votes. */
  voted_out: string | null;
  voted_out_was_imposter: boolean;
  /** Whether this round ended its set: an imposter was voted out, or it was the third round. */
  ends_set: boolean;
  /** The set's imposters. Empty unless `ends_set`. */
  imposter_ids: string[];
  /** Everyone's points over the sets played so far, most first. `null` unless `ends_set`. */
  scores: PlayerScore[] | null;
}

// Times are milliseconds since the Unix epoch on the server's clock.

export interface RoundView {
  round_number: number;
  phase: Phase;
  set_number: number;
  /** 1 to 3. */
  round_in_set: number;
  /** Who picks the set's mode; `null` unless a set starts with a choice of modes. */
  chooser_id: string | null;
  /** The modes the chooser can pick from. Empty unless choosing. */
  choices: Mode[];
  /** `null` while choosing. */
  mode: Mode | null;
  /** The innocents' prompt, once voting opens. */
  prompt: string | null;
  /** Everyone's answers in a written round, once voting opens. */
  answers: Answer[];
  /**
   * When the current step ends: choosing, reading (answering, no `answer_at`), the
   * countdown and showing answers (answering with `answer_at`), voting, or
   * the results before the next round (`null` after the last round).
   */
  deadline: number | null;
  /** When everyone answers at once; `null` until the countdown starts. */
  answer_at: number | null;
  /** Players who have read their question (or written their answer). */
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
  | {
      /** A player was kicked. The counts are the current round's afterwards; `round_number` is null before the first round. */
      type: "player_removed";
      player: Player;
      round_number: number | null;
      ready_ids: string[];
      voter_ids: string[];
      total: number;
    }
  | {
      type: "round_started";
      round_number: number;
      phase: Phase;
      set_number: number;
      round_in_set: number;
      chooser_id: string | null;
      choices: Mode[];
      mode: Mode | null;
      deadline: number | null;
      /** Player socket only, once the round has a mode. */
      assignment?: Assignment;
    }
  | { type: "mode_chosen"; round_number: number; mode: Mode; deadline: number | null; assignment?: Assignment }
  | { type: "player_ready"; round_number: number; player_id: string; ready: number; total: number }
  | { type: "countdown_started"; round_number: number; answer_at: number; voting_at: number }
  | { type: "voting_started"; round_number: number; deadline: number | null; prompt: string | null; answers: Answer[] }
  | { type: "vote_cast"; round_number: number; voter_id: string; votes: number; total: number }
  | { type: "round_revealed"; result: RoundResult; next_round_at: number | null }
  | { type: "phase_changed"; round_number: number; phase: Phase }
  | { type: "game_ended" }
  | { type: "error"; error: string };
