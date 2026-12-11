import type { GameDetail, ImposterSettings, Mode, ModeInfo, Player, RoundView } from "./types";

const BASE = "/api/v1";

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  let res: Response;
  try {
    res = await fetch(BASE + path, {
      method,
      headers: body === undefined ? undefined : { "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new ApiError("Can't reach the server", 0);
  }
  const text = await res.text();
  const data = text ? JSON.parse(text) : null;
  if (!res.ok) {
    throw new ApiError(data?.error ?? `Request failed (${res.status})`, res.status);
  }
  return data as T;
}

const imposter = (gameId: string) => `/game/${encodeURIComponent(gameId)}/imposter`;

export const api = {
  /** Leave `modes` out to use the server's defaults. */
  createImposterGame: (settings: Omit<ImposterSettings, "modes"> & { modes?: Mode[] }) =>
    request<GameDetail>("POST", "/game", { game_type: "imposter", ...settings }),
  getGame: (gameId: string) => request<GameDetail>("GET", `/game/${encodeURIComponent(gameId)}`),
  joinGame: (gameId: string, name: string) =>
    request<Player>("POST", "/player", { game_id: gameId, name }),

  listModes: () => request<ModeInfo[]>("GET", "/imposter/modes"),
  startRound: (gameId: string) => request<RoundView>("POST", `${imposter(gameId)}/rounds`),
  chooseMode: (gameId: string, playerId: string, mode: Mode) =>
    request<RoundView>("POST", `${imposter(gameId)}/rounds/current/mode`, { player_id: playerId, mode }),
  markReady: (gameId: string, playerId: string) =>
    request<RoundView>("POST", `${imposter(gameId)}/rounds/current/ready`, { player_id: playerId }),
  /** Write (or rewrite) an answer in a written round, which also marks the player ready. */
  submitAnswer: (gameId: string, playerId: string, text: string) =>
    request<RoundView>("POST", `${imposter(gameId)}/rounds/current/answer`, { player_id: playerId, text }),
  /** Choose whom to vote for without submitting. Submitted automatically if voting runs out. */
  selectVote: (gameId: string, voterId: string, targetId: string) =>
    request<RoundView>("PUT", `${imposter(gameId)}/rounds/current/selection`, {
      voter_id: voterId,
      target_id: targetId,
    }),
  submitVote: (gameId: string, voterId: string, targetId: string) =>
    request<RoundView>("POST", `${imposter(gameId)}/rounds/current/votes`, {
      voter_id: voterId,
      target_id: targetId,
    }),
  reveal: (gameId: string) => request<RoundView>("POST", `${imposter(gameId)}/rounds/current/reveal`),
};

/** Absolute ws:// or wss:// URL for an API path, relative to the current page. */
export function wsUrl(path: string): string {
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  return `${proto}//${location.host}${BASE}${path}`;
}

export const socketPaths = {
  player: (gameId: string, playerId: string) =>
    `/game/${encodeURIComponent(gameId)}/ws?player_id=${encodeURIComponent(playerId)}`,
  tv: (gameId: string) => `${imposter(gameId)}/tv`,
};
