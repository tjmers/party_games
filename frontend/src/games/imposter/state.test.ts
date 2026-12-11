import { describe, expect, it } from "vitest";
import type { GameDetail, Player, RoundResult } from "../../api/types";
import { scoreSize } from "./Result";
import { initialState, reduce, roundLabel, type Action, type ImposterState } from "./state";

const player = (id: string): Player => ({ id, game_id: "g", name: id.toUpperCase(), created_at: "" });

const game: GameDetail = {
  id: "g",
  game_type: "imposter",
  status: "lobby",
  created_at: "",
  max_players: 32,
  settings: {
    num_imposters: 1,
    num_sets: 3,
    modes: ["raise_hand", "point"],
    choose_seconds: 15,
    read_seconds: 20,
    vote_seconds: 30,
    results_seconds: 15,
    write_seconds: 60,
  },
  players: [player("a"), player("b"), player("c")],
};

const result: RoundResult = {
  round_number: 1,
  set_number: 1,
  round_in_set: 1,
  mode: "raise_hand",
  prompt: "Can you swim?",
  votes: [],
  tally: [{ player_id: "a", votes: 2 }],
  voted_out: "a",
  voted_out_was_imposter: true,
  ends_set: true,
  imposter_ids: ["a"],
  scores: [{ player_id: "b", points: 3 }],
};

/** A `round_started` event for the first set, already in answering. */
const startedEvent = (round_number: number, extra: Partial<Extract<Action, { type: "round_started" }>> = {}): Action => ({
  type: "round_started",
  round_number,
  phase: "answering",
  set_number: 1,
  round_in_set: round_number,
  chooser_id: null,
  choices: [],
  mode: "raise_hand",
  deadline: null,
  ...extra,
});
const started = (round_number: number) => startedEvent(round_number);

function run(...events: Parameters<typeof reduce>[1][]): ImposterState {
  return events.reduce(reduce, initialState);
}

describe("imposter reducer", () => {
  it("takes everything from a snapshot", () => {
    const s = run({ type: "snapshot", game, round: null, viewer: "tv", voter_ids: ["b"] });
    expect(s.game).toBe(game);
    expect(s.voterIds).toEqual(["b"]);
  });

  it("adds joining players once", () => {
    const d = player("d");
    const s = run(
      { type: "snapshot", game, round: null },
      { type: "player_joined", player: d },
      { type: "player_joined", player: d },
    );
    expect(s.game?.players.map((p) => p.id)).toEqual(["a", "b", "c", "d"]);
  });

  it("drops removed players and takes the round's new counts", () => {
    let s = run(
      { type: "snapshot", game, round: null },
      startedEvent(1, { deadline: 1000 }),
      { type: "voting_started", round_number: 1, deadline: 2000, prompt: "Can you swim?", answers: [] },
      { type: "own_vote", round_number: 1, own_vote: { target_id: "c", submitted: true } },
      { type: "vote_cast", round_number: 1, voter_id: "b", votes: 1, total: 3 },
    );
    s = reduce(s, { type: "player_removed", player: player("c"), round_number: 1, ready_ids: [], voter_ids: [], total: 2 });
    expect(s.game?.players.map((p) => p.id)).toEqual(["a", "b"]);
    expect(s.round).toMatchObject({ votes_cast: 0, total_players: 2, own_vote: null });
    expect(s.voterIds).toEqual([]);
  });

  it("plays a round through to the reveal", () => {
    const assignment = { player_id: "b", is_imposter: false, prompt: "Can you swim?" };
    let s = run(
      { type: "snapshot", game, round: null },
      startedEvent(1, { deadline: 1000, assignment }),
    );
    expect(s.game?.status).toBe("in_progress");
    expect(s.round).toMatchObject({
      phase: "answering",
      set_number: 1,
      round_in_set: 1,
      total_players: 3,
      assignment,
      deadline: 1000,
      answer_at: null,
      ready_ids: [],
      prompt: null,
      answers: [],
    });

    s = reduce(s, { type: "player_ready", round_number: 1, player_id: "a", ready: 1, total: 3 });
    s = reduce(s, { type: "player_ready", round_number: 1, player_id: "a", ready: 1, total: 3 });
    expect(s.round?.ready_ids).toEqual(["a"]);

    s = reduce(s, { type: "countdown_started", round_number: 1, answer_at: 1500, voting_at: 1900 });
    expect(s.round).toMatchObject({ phase: "answering", answer_at: 1500, deadline: 1900 });

    s = reduce(s, { type: "voting_started", round_number: 1, deadline: 5000, prompt: "Can you swim?", answers: [] });
    expect(s.round).toMatchObject({ phase: "voting", deadline: 5000, prompt: "Can you swim?" });

    s = reduce(s, { type: "vote_cast", round_number: 1, voter_id: "b", votes: 1, total: 3 });
    s = reduce(s, { type: "vote_cast", round_number: 1, voter_id: "b", votes: 1, total: 3 });
    expect(s.voterIds).toEqual(["b"]);
    expect(s.round?.votes_cast).toBe(1);

    s = reduce(s, { type: "round_revealed", result, next_round_at: 9000 });
    expect(s.round).toMatchObject({ phase: "revealed", result, deadline: 9000 });
    expect(s.round?.assignment).toBe(assignment);
  });

  it("waits for the chooser, then takes the mode and assignment", () => {
    const assignment = { player_id: "b", is_imposter: true, prompt: null };
    let s = run(
      { type: "snapshot", game, round: null },
      startedEvent(1, { phase: "choosing", chooser_id: "c", choices: ["raise_hand", "point"], mode: null, deadline: 500 }),
    );
    expect(s.round).toMatchObject({
      phase: "choosing",
      chooser_id: "c",
      choices: ["raise_hand", "point"],
      mode: null,
      assignment: null,
      deadline: 500,
    });

    s = reduce(s, { type: "mode_chosen", round_number: 1, mode: "point", deadline: 2000, assignment });
    expect(s.round).toMatchObject({ phase: "answering", chooser_id: "c", choices: [], mode: "point", assignment, deadline: 2000 });
  });

  it("shows written answers when voting opens", () => {
    const answers = [
      { player_id: "a", text: "Matilda" },
      { player_id: "b", text: "Holes" },
    ];
    let s = run({ type: "snapshot", game, round: null }, startedEvent(1, { set_number: 3, mode: "written" }));
    s = reduce(s, { type: "voting_started", round_number: 1, deadline: 5000, prompt: "A book you read as a kid", answers });
    expect(s.round).toMatchObject({ phase: "voting", prompt: "A book you read as a kid", answers });
  });

  it("keeps a submitted vote over a late selection response", () => {
    let s = run({ type: "snapshot", game, round: null }, started(1));
    s = reduce(s, { type: "own_vote", round_number: 1, own_vote: { target_id: "a", submitted: false } });
    expect(s.round?.own_vote).toEqual({ target_id: "a", submitted: false });
    s = reduce(s, { type: "own_vote", round_number: 1, own_vote: { target_id: "c", submitted: true } });
    s = reduce(s, { type: "own_vote", round_number: 1, own_vote: { target_id: "a", submitted: false } });
    expect(s.round?.own_vote).toEqual({ target_id: "c", submitted: true });
  });

  it("clears voters when a new round starts", () => {
    const s = run(
      { type: "snapshot", game, round: null, voter_ids: ["a", "b"] },
      started(2),
    );
    expect(s.voterIds).toEqual([]);
    expect(s.round?.assignment).toBeNull();
  });

  it("ignores events for another round", () => {
    const s1 = run(
      { type: "snapshot", game, round: null },
      started(2),
    );
    const s2 = reduce(s1, { type: "voting_started", round_number: 1, deadline: null, prompt: null, answers: [] });
    expect(s2).toBe(s1);
  });

  it("marks the game finished", () => {
    const s = run({ type: "snapshot", game, round: null }, { type: "game_ended" });
    expect(s.game?.status).toBe("finished");
  });

  it("labels rounds by set", () => {
    expect(roundLabel(game, { set_number: 1, round_in_set: 2 })).toBe("Set 1 of 3 · Round 2 of 3");
    expect(roundLabel(game, { set_number: 3, round_in_set: 1 })).toBe("Final set · Round 1 of 3");
  });
});

describe("scoreSize", () => {
  it("grows linearly with points", () => {
    expect(scoreSize(0, 0, 6)).toBe(1);
    expect(scoreSize(3, 0, 6)).toBe(2.25);
    expect(scoreSize(6, 0, 6)).toBe(3.5);
  });

  it("sizes everyone the same when the points are level", () => {
    expect(scoreSize(2, 2, 2)).toBe(2.25);
  });
});
