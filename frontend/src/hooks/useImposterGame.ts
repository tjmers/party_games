import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { wsUrl } from "../api/client";
import type { GameEvent } from "../api/types";
import { initialState, reduce } from "../games/imposter/state";

const MAX_BACKOFF_MS = 10_000;

/**
 * Follow an imposter game over a WebSocket at `path` (an API path).
 *
 * Reconnects with backoff, and each reconnect starts from a fresh snapshot.
 * The server closes the socket once the game has finished; then this stops.
 * If a connection closes before sending anything, `check` runs: if it returns
 * a message, the failure is treated as permanent (e.g. unknown game).
 *
 * Every message carries the server's clock, so `serverNow()` gives the
 * server's current time for timers and the synced countdown.
 */
export function useImposterGame(path: string | null, check: () => Promise<string | null>) {
  const [state, dispatch] = useReducer(reduce, initialState);
  // Server clock minus ours. Each sample is early by the message's travel
  // time, which is small on a LAN.
  const offset = useRef(0);
  const serverNow = useCallback(() => Date.now() + offset.current, []);
  const [connected, setConnected] = useState(false);
  const [fatal, setFatal] = useState<string | null>(null);

  useEffect(() => {
    if (!path) return;
    let socket: WebSocket | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    let attempt = 0;

    const connect = () => {
      let gotMessage = false;
      let finished = false;
      socket = new WebSocket(wsUrl(path));
      socket.onopen = () => setConnected(true);
      socket.onmessage = (msg) => {
        gotMessage = true;
        attempt = 0;
        const event = JSON.parse(msg.data) as GameEvent;
        if (typeof event.server_time === "number") offset.current = event.server_time - Date.now();
        if (event.type === "game_ended") finished = true;
        if (event.type === "snapshot" && event.game.status === "finished") finished = true;
        dispatch(event);
      };
      socket.onclose = async () => {
        setConnected(false);
        if (stopped || finished) return;
        if (!gotMessage) {
          const problem = await check().catch(() => null);
          if (stopped) return;
          if (problem) {
            setFatal(problem);
            return;
          }
        }
        const delay = Math.min(500 * 2 ** attempt++, MAX_BACKOFF_MS);
        timer = setTimeout(connect, delay);
      };
    };

    connect();
    return () => {
      stopped = true;
      clearTimeout(timer);
      socket?.close();
    };
    // `check` is intentionally not a dependency: it only runs on failure.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path]);

  return { state, dispatch, connected, fatal, serverNow };
}
