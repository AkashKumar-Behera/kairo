import type { UiEvent } from "./kairo";

export type Item =
  | { kind: "you"; id: string; text: string; stable: string; final: boolean }
  | { kind: "kairo"; id: string; text: string; done: boolean; ok: boolean; seconds?: number }
  | { kind: "action"; id: string; text: string; instant: boolean; ms: number };

export interface LogLine {
  id: number;
  at: Date;
  level: "info" | "warn" | "error";
  text: string;
}

let seq = 0;
const nextId = () => `i${++seq}`;

/** Folds one event into the conversation thread. Pure, so it is easy to reason about. */
export function applyEvent(items: Item[], e: UiEvent): Item[] {
  switch (e.type) {
    case "transcript": {
      const id = `u${e.utt}`;
      const i = items.findIndex((x) => x.id === id);
      const item: Item = { kind: "you", id, text: e.text, stable: e.stable, final: e.is_final };
      if (i >= 0) return items.map((x, j) => (j === i ? item : x));
      return [...items, item];
    }
    case "action":
      return [...items, { kind: "action", id: nextId(), text: e.text, instant: e.instant, ms: e.ms }];
    case "reply_delta": {
      const last = items[items.length - 1];
      if (last && last.kind === "kairo" && !last.done) {
        return [...items.slice(0, -1), { ...last, text: last.text + e.delta }];
      }
      return [...items, { kind: "kairo", id: nextId(), text: e.delta, done: false, ok: true }];
    }
    case "reply": {
      const last = items[items.length - 1];
      const done: Item = { kind: "kairo", id: nextId(), text: e.text, done: true, ok: e.ok, seconds: e.seconds };
      if (last && last.kind === "kairo" && !last.done) {
        return [...items.slice(0, -1), { ...done, id: last.id, text: e.text || last.text }];
      }
      return e.text ? [...items, done] : items;
    }
    default:
      return items;
  }
}
