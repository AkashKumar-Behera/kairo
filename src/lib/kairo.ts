import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Mode = "standard" | "fast";
export type SessionState = "off" | "starting" | "on" | "stopping";
export type Phase = "idle" | "starting" | "listening" | "hearing" | "thinking" | "acting" | "stopping" | "error";

export interface Settings {
  mode: Mode;
  mic: string;
  speech_model: "english" | "multilingual";
  language: "auto" | "en" | "hi";
  use_gpu: boolean;
  partials_to_brain: boolean;
  workspace: string;
}

export interface Status {
  version: string;
  brain_model: string;
  shortcut: string;
  session: SessionState;
  phase: Phase;
  text: string;
  settings: Settings;
  models_ok: boolean;
}

export type UiEvent =
  | { type: "session"; state: SessionState; detail: string }
  | { type: "status"; phase: Phase; text: string }
  | { type: "level"; value: number }
  | { type: "transcript"; utt: number; text: string; stable: string; is_final: boolean }
  | { type: "action"; utt: number; text: string; ms: number; instant: boolean }
  | { type: "reply_delta"; delta: string }
  | { type: "reply"; text: string; ok: boolean; seconds: number }
  | { type: "log"; level: "info" | "warn" | "error"; text: string };

const inApp = isTauri();

const browserStatus: Status = {
  version: "dev",
  brain_model: "gemini-helium-low",
  shortcut: "Ctrl+Alt+Space",
  session: "off",
  phase: "idle",
  text: "Browser preview · the app core is not running",
  models_ok: false,
  settings: {
    mode: "standard",
    mic: "",
    speech_model: "english",
    language: "auto",
    use_gpu: true,
    partials_to_brain: false,
    workspace: "C:\\Development\\kairo",
  },
};

export const kairo = {
  status: (): Promise<Status> => (inApp ? invoke<Status>("kairo_status") : Promise.resolve(browserStatus)),
  toggle: (): Promise<void> => (inApp ? invoke("session_toggle") : Promise.resolve()),
  stop: (): Promise<void> => (inApp ? invoke("session_stop") : Promise.resolve()),
  send: (text: string): Promise<void> => (inApp ? invoke("send_text", { text }) : Promise.resolve()),
  saveSettings: (settings: Settings): Promise<void> => (inApp ? invoke("save_settings", { settings }) : Promise.resolve()),
  mics: (): Promise<string[]> => (inApp ? invoke<string[]>("list_mics") : Promise.resolve([])),
  onEvent: (cb: (e: UiEvent) => void): Promise<UnlistenFn> =>
    inApp ? listen<UiEvent>("kairo", (e) => cb(e.payload)) : Promise.resolve(() => {}),
};
