import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Mode = "standard" | "fast";
export type SessionState = "off" | "starting" | "on" | "stopping";
export type Phase = "idle" | "starting" | "listening" | "hearing" | "thinking" | "acting" | "stopping" | "error";

export interface Settings {
  mode: Mode;
  mic: string;
  speech: "hinglish" | "english" | "hindi";
  use_gpu: boolean;
  partials_to_brain: boolean;
  workspace: string;
  allow_delete: boolean;
  delete_allow: string[];
  coding_tool: "claude" | "antigravity";
  bubble: boolean;
  stop_words: string[];
  admin_allow: string[];
  browser: "extension" | "cdp";
  accounts: Account[];
  account: string;
  voice_speaker: string;
  voice_duplex: boolean;
  reply_language: "hinglish" | "english" | "hindi";
  parallel_agents: boolean;
  show_mode: boolean;
  work_glow: boolean;
  work_display: "main" | "second";
  remote: boolean;
  remote_token?: string;
}

export interface RemoteStatus {
  on: boolean;
  links: string[];
  viewers: number;
  tailscale: string[];
}

export interface Account {
  id: string;
  label: string;
}

export interface AccountStatus {
  id: string;
  label: string;
  active: boolean;
  signed_in: boolean;
  bars: UsageBar[];
  error: string | null;
}

export interface Status {
  version: string;
  brain_model: string;
  shortcut: string;
  session: SessionState;
  phase: Phase;
  text: string;
  standard: boolean;
  diary_entries: number;
  settings: Settings;
  models_ok: boolean;
  admin_helper: boolean;
}

export interface SlashCommand {
  name: string;
  description: string;
}

export type StepId = "account" | "agent" | "apps" | "mic";
export interface Step {
  id: StepId;
  label: string;
  state: "run" | "ok" | "fail" | "wait";
  detail: string;
}

export interface UsageBar {
  group: string;
  name: string;
  description?: string;
  window?: string;
  used_percent: number | null;
  /** what the Antigravity app shows ("22% left") */
  left_percent?: number | null;
  resets?: string;
}

export interface Element {
  n: number;
  kind: string;
  name: string;
  rect: [number, number, number, number];
}

export type UiEvent =
  | { type: "session"; state: SessionState; detail: string }
  | { type: "status"; phase: Phase; text: string }
  | { type: "level"; value: number }
  | { type: "transcript"; utt: number; text: string; stable: string; is_final: boolean }
  | { type: "action"; utt: number; text: string; ms: number; instant: boolean }
  | { type: "reply_delta"; delta: string }
  | { type: "reply"; text: string; ok: boolean; seconds: number }
  | { type: "log"; level: "info" | "warn" | "error"; text: string }
  | { type: "ask"; id: number; kind: string; say: string }
  | { type: "ask_done"; id: number; yes: boolean }
  | { type: "settings"; settings: Settings }
  | { type: "numbers"; window: string; items: Element[] }
  | { type: "notice"; text: string; detail: string }
  | { type: "step"; id: StepId; label: string; state: "run" | "ok" | "fail"; detail: string }
  | { type: "mic"; live: boolean; muted: boolean }
  | { type: "terminal"; text: string }
  | { type: "mirror"; who: "owner" | "helium"; text: string; voice: boolean }
  | { type: "usage"; bars: UsageBar[]; raw: unknown }
  | { type: "panel"; cmd: string; text: string };

const inApp = isTauri();

const browserStatus: Status = {
  version: "dev",
  brain_model: "gemini-helium-low",
  shortcut: "Ctrl+Alt+Space",
  session: "off",
  phase: "idle",
  text: "Browser preview · the app core is not running",
  standard: false,
  diary_entries: 0,
  models_ok: false,
  admin_helper: false,
  settings: {
    mode: "standard",
    mic: "",
    speech: "hinglish",
    use_gpu: true,
    partials_to_brain: false,
    workspace: "C:\\Development\\kairo",
    allow_delete: false,
    delete_allow: [],
    coding_tool: "claude",
    bubble: true,
    stop_words: ["kairo stop", "stop stop", "ruko ruko", "bas bas"],
    admin_allow: [],
    browser: "extension",
    accounts: [],
    account: "main",
    voice_speaker: "",
    voice_duplex: false,
    reply_language: "hinglish",
    parallel_agents: true,
    show_mode: false,
    work_glow: true,
    remote: false,
    work_display: "main",
  },
};

const call = <T>(cmd: string, args?: Record<string, unknown>, fallback?: T): Promise<T> =>
  inApp ? invoke<T>(cmd, args) : Promise.resolve(fallback as T);

export const kairo = {
  status: () => call<Status>("kairo_status", undefined, browserStatus),
  toggle: () => call<void>("session_toggle"),
  stop: () => call<void>("session_stop"),
  mic: () => call<void>("mic_button"),
  end: () => call<void>("end_button"),
  live: () => call<void>("live_button"),
  interrupt: () => call<void>("interrupt_reply"),
  send: (text: string) => call<void>("send_text", { text }),
  answer: (id: number, yes: boolean) => call<boolean>("answer_ask", { id, yes }, true),
  saveSettings: (settings: Settings) => call<void>("save_settings", { settings }),
  mics: () => call<string[]>("list_mics", undefined, []),
  slashList: () => call<SlashCommand[]>("slash_list", undefined, []),
  runSlash: (cmd: string) => call<void>("run_slash", { cmd }),
  usage: () => call<void>("usage_refresh"),
  terminalKeys: (keys: string) => call<void>("terminal_keys", { keys }),
  showNumbers: () => call<string>("show_numbers", undefined, ""),
  undo: () => call<string>("undo_last", undefined, ""),
  overlayHide: () => call<void>("overlay_hide"),
  installAdmin: () => call<string>("install_admin_helper", undefined, ""),
  remoteStatus: () => call<RemoteStatus>("remote_status", undefined, { on: false, links: [], viewers: 0, tailscale: [] }),
  remoteNewLink: () => call<RemoteStatus>("remote_new_link", undefined, { on: false, links: [], viewers: 0, tailscale: [] }),
  accounts: () => call<AccountStatus[]>("accounts_list", undefined, []),
  accountUsage: (id: string) => call<UsageBar[]>("account_usage", { id }, []),
  accountConnect: (label: string) => call<Settings>("account_connect", { label }),
  accountSignIn: (id: string) => call<void>("account_sign_in", { id }),
  accountUse: (id: string) => call<Settings>("account_use", { id }),
  accountRename: (id: string, label: string) => call<Settings>("account_rename", { id, label }),
  accountRemove: (id: string) => call<Settings>("account_remove", { id }),
  onEvent: (cb: (e: UiEvent) => void): Promise<UnlistenFn> =>
    inApp ? listen<UiEvent>("kairo", (e) => cb(e.payload)) : Promise.resolve(() => {}),
};
