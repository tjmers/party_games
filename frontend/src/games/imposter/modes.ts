import type { Mode } from "../../api/types";

/** How each mode is shown. The server's mode catalog decides which exist and which are on by default. */
export interface ModeDisplay {
  emoji: string;
  name: string;
  /** What to do with the prompt, shown with it. */
  how: string;
  /** What the imposter is told to do. */
  bluff: string;
  /** Shown when the countdown hits zero. */
  go: string;
}

export const MODES: Record<Mode, ModeDisplay> = {
  raise_hand: {
    emoji: "✋",
    name: "Raise your hand",
    how: "Raise your hand if your answer is yes.",
    bluff: "Everyone else will raise a hand, or not. Guess which!",
    go: "Hands up, or not!",
  },
  point: {
    emoji: "👉",
    name: "Point at someone",
    how: "Point at the player who fits best.",
    bluff: "Everyone else will point at someone. Follow the crowd!",
    go: "Point now!",
  },
  fingers: {
    emoji: "🖐️",
    name: "Fingers",
    how: "Hold up a number of fingers, 0 to 10.",
    bluff: "Everyone else will hold up some fingers. Pick a believable number!",
    go: "Show your fingers!",
  },
  object: {
    emoji: "📦",
    name: "Grab an object",
    how: "Grab an object that fits and hold it up.",
    bluff: "Everyone else will grab an object. Grab something that blends in!",
    go: "Hold it up!",
  },
  emote: {
    emoji: "🎭",
    name: "Emote",
    how: "Act it out.",
    bluff: "Everyone else will act something out. Blend in!",
    go: "Act it out!",
  },
  written: {
    emoji: "✍️",
    name: "Write an answer",
    how: "Write a short answer on your phone.",
    bluff: "Your prompt is a little different from everyone else's. Write something that blends in!",
    go: "Answers are in!",
  },
};

export const modeLabel = (mode: Mode) => `${MODES[mode].emoji} ${MODES[mode].name}`;
