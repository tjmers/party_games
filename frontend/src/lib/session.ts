// Per-device memory, so a phone that reloads mid-game picks up where it was.

const playerKey = (gameId: string) => `pg:player:${gameId}`;

function get(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function set(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Storage can be unavailable (e.g. some private modes); the game still works without it.
  }
}

export const session = {
  playerId: (gameId: string) => get(playerKey(gameId)),
  setPlayerId: (gameId: string, playerId: string | null) => set(playerKey(gameId), playerId),
};

/** Pull a game ID out of a pasted join link, or return the trimmed input. */
export function parseGameId(input: string): string {
  const trimmed = input.trim();
  const match = trimmed.match(/\/(?:join|play|tv)\/([^/?#\s]+)/);
  return match ? decodeURIComponent(match[1]) : trimmed;
}
