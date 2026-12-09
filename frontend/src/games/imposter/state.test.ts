import { describe, expect, it } from "vitest";
import type { GameDetail, Player, RoundResult } from "../../api/types";
import { initialState, reduce, type ImposterState } from "./state";

const player = (id: string): Player => ({ id, game_id: "g", name: id.toUpperCase(), created_at: "" });

const game: GameDetail = {
  id: "g",
  game_type: "imposter",
  status: "lobby",
  created_at: "",
  settings: { num_imposters: 1, num_rounds: 3 },
  players: [player("a"), player("b"), player("c")],
};

const result: RoundResult = {
  round_number: 1,
  prompt: "Can you swim?",
  imposter_ids: ["a"],
  votes: [],
  tally: [{ player_id: "a", votes: 2 }],
  most_voted: ["a"],
  imposters_caught: true,
};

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

  it("plays a round through to the reveal", () => {
    const assignment = { player_id: "b", is_imposter: false, prompt: "Can you swim?" };
    let s = run(
      { type: "snapshot", game, round: null },
      { type: "round_started", round_number: 1, assignment },
    );
    expect(s.game?.status).toBe("in_progress");
    expect(s.round).toMatchObject({ phase: "answering", total_players: 3, assignment });

    s = reduce(s, { type: "voting_started", round_number: 1 });
    expect(s.round?.phase).toBe("voting");

    s = reduce(s, { type: "vote_cast", round_number: 1, voter_id: "b", votes: 1, total: 3 });
    s = reduce(s, { type: "vote_cast", round_number: 1, voter_id: "b", votes: 1, total: 3 });
    expect(s.voterIds).toEqual(["b"]);
    expect(s.round?.votes_cast).toBe(1);

    s = reduce(s, { type: "round_revealed", result });
    expect(s.round).toMatchObject({ phase: "revealed", result });
    expect(s.round?.assignment).toBe(assignment);
  });

  it("clears voters when a new round starts", () => {
    const s = run(
      { type: "snapshot", game, round: null, voter_ids: ["a", "b"] },
      { type: "round_started", round_number: 2 },
    );
    expect(s.voterIds).toEqual([]);
    expect(s.round?.assignment).toBeNull();
  });

  it("ignores events for another round", () => {
    const s1 = run(
      { type: "snapshot", game, round: null },
      { type: "round_started", round_number: 2 },
    );
    const s2 = reduce(s1, { type: "voting_started", round_number: 1 });
    expect(s2).toBe(s1);
  });

  it("marks the game finished", () => {
    const s = run({ type: "snapshot", game, round: null }, { type: "game_ended" });
    expect(s.game?.status).toBe("finished");
  });
});
