# Kairo — plan

Kairo is a voice-controlled laptop assistant. Windows first, macOS later. This file is the source of truth for the
architecture and the build order. Each phase ends with: build, test, local commit, short report, then a stop until
the owner says OK. Commits are local only; nothing is ever pushed.

Machine this is planned for: Windows 11, RTX 4050 Laptop GPU (6 GB), 16 GB RAM, Rust 1.99 (MSVC), Node 24, `agy`
installed and signed in.

---

## 1. Architecture

```
                 ┌──────────────────────── Kairo desktop app (Tauri v2) ────────────────────────┐
                 │  React UI: mic button · live transcript · "what Kairo is doing" · settings   │
                 │                         ▲ events            │ commands                       │
                 │                         │                   ▼                                │
                 │   crates/app  ── Session owner (off → starting → on → stopping → off)        │
                 │      │ start/stop everything together; nothing heavy runs while "off"       │
                 └──────┼───────────────────────────────────────────────────────────────────────┘
                        │
   ┌────────────────────┼─────────────────────┬───────────────────────────┬──────────────────────┐
   ▼                    ▼                     ▼                           ▼                      ▼
crates/voice        crates/brain          crates/mcp-laptop          crates/mcp-browser      crates/vision
mic + Whisper       warm `agy` process     stdio MCP server (Rust)    Playwright MCP          Qwen3-VL-4B
(local, only in     Gemini Helium (low)    mouse · keyboard · apps    (extension mode →       via Ollama :11434
 a session)         stream-json in/out     windows · files · volume   your open Chrome/Brave) keep_alive tied to
partials (Fast) ──► reads AGENTS.md,       screen-state log (UIA)     CDP fallback port       the session; images
final text (Std)    skills/, MCP config    numbered elements          page → text "cards"     only in RAM
                         │  calls tools ──────────▲───────────────────────────▲
                         └────────────────────────┴───────────────────────────┘
```

### The session

The app owns one `Session`. Starting it, in parallel:

1. spawn the brain (`agy --print --input-format stream-json --output-format stream-json --model gemini-helium-low
   --effort low`, working directory = this folder) so the first command does not pay a cold start;
2. open the microphone and load the Whisper model;
3. start the screen-state listener (Windows UI Automation / WinEvent hooks);
4. (Phase 4) tell Ollama to load the vision model (`keep_alive` while the session lives).

Stopping it undoes all four: kill the brain, close the mic and free Whisper, unhook the listener, send Ollama
`keep_alive: 0`, drop every in-RAM image. "Off" means **no process, no mic, no model in memory**.

### Two voice modes

| | Standard | Fast |
|---|---|---|
| Speech in | Antigravity's own live voice if `agy` exposes it to an embedding app (open question, see risks); otherwise Whisper on the whole utterance | Whisper streaming partials (~250–400 ms hops) |
| Brain sees | the finished sentence | stable partial prefixes as they settle, then the final sentence |
| Acts | after the sentence ends | as soon as intent is unambiguous |
| Instant path | — | local matcher: "open/launch/go to `<known app or site>`" runs straight on mcp-laptop with no model call |

Fast-mode safety: only *safe, idempotent* actions (open/focus an app, open a site) may run on a partial. Anything
that types, clicks, sends, closes or deletes waits for the final sentence. Each action carries the utterance id so
a later partial or the final text cannot trigger it twice.

### Local first

The brain is told (AGENTS.md + skills) to use the local MCPs before anything else: `kairo-laptop` for the OS,
Playwright for the browser, vision only when UI Automation cannot answer. The folder MCP configs list only local
servers. No remote MCP is configured in this folder.

### Memory and context

Plain files inside this folder, so they are easy to read and edit:

- `memory/profile.md` – preferences the owner states ("my browser is Brave").
- `memory/apps.md`, `memory/sites.md` – spoken names → app ids / URLs (feeds Fast mode's instant path).
- `memory/session/` – per-session scratch (git-ignored).
- `memory/screen-log.jsonl` – rotating, timestamped "what is on screen" log (git-ignored, text only, short).

---

## 2. Folder structure

```
kairo/
├─ Cargo.toml              Rust workspace
├─ package.json            frontend + Tauri CLI
├─ index.html, vite.config.ts, tsconfig.json
├─ src/                    React UI (TypeScript)
│  ├─ App.tsx, styles.css
│  └─ lib/kairo.ts         typed calls into the Rust side
├─ crates/
│  ├─ app/                 Tauri shell, session owner (bin: kairo)
│  │  ├─ tauri.conf.json, capabilities/, icons/
│  ├─ voice/               mic + Whisper, Standard/Fast modes
│  ├─ brain/               warm agy process, NDJSON protocol
│  ├─ mcp-laptop/          local stdio MCP server (bin: kairo-mcp-laptop)
│  ├─ mcp-browser/         Playwright MCP launcher, CDP fallback, page → cards
│  └─ vision/              Ollama client, RAM-only screenshot ring
├─ skills/                 SKILL.md files the brain follows
├─ memory/                 file-based memory (runtime parts git-ignored)
├─ tests/                  end-to-end scripts (Phase 4)
├─ AGENTS.md               rules for the model
├─ .mcp.json               Claude Code: local MCPs only
└─ .agents/mcp_config.json Antigravity CLI: local MCPs only
```

Git-ignored: `node_modules`, `target`, `dist`, `.env`, `models`, `logs`, `screenshots`, runtime memory.

---

## 3. Phases

### Phase 1 — Setup + plan
- [x] `C:\Development\kairo`, `git init`, `.gitignore`, `README.md`
- [x] Tauri v2 + React + TypeScript; Cargo workspace with `app`, `voice`, `brain`, `mcp-laptop`, `mcp-browser`, `vision`
- [x] `PLAN.md`, `AGENTS.md`, `skills/*/SKILL.md` first drafts
- [x] `.mcp.json` and `.agents/mcp_config.json` (local MCPs only)
- [x] `kairo-mcp-laptop` answers MCP `initialize` / `tools/list` / `laptop_health` over stdio
- [x] App opens an empty window in the new UI style
- [x] Commit `phase 1: setup`

**Test:** `npm run check`; `cargo test --workspace`; `npm run tauri dev` shows the window; pipe an `initialize`
line into `target/debug/kairo-mcp-laptop.exe` and get a reply.

### Phase 2 — Voice + brain + UI
- [ ] Decide the Whisper runtime (see risk R1) and fetch the model into `models/` (git-ignored)
- [ ] `voice`: mic capture (cpal/WASAPI), VAD, Whisper; streaming partials for Fast mode; nothing open when off
- [ ] `brain`: spawn warm `agy` on session start, NDJSON in/out, kill on stop; surface its steps as status events
- [ ] Find out whether `agy` exposes its live voice to an embedding app (R2); wire Standard mode to it or to Whisper
- [ ] Fast mode: stable-prefix streaming to the brain + local instant path for app/site names
- [ ] UI: mic button with real states, live transcript, status line ("Opening Chrome…"), settings (mode, mic,
      model paths), keyboard shortcut to start/stop a session
- [ ] Commit `phase 2`

**Test:** unit tests for the partial-stabiliser and the instant-path matcher; a recorded WAV through Whisper gives
the expected text; brain round-trip with a typed prompt; manual: say "open Notepad" in both modes, check the UI.

### Phase 3 — Local MCPs + rules/skills
- [ ] `mcp-laptop` tools: mouse (move/click/scroll/drag), keyboard (type/hotkey), apps (open/close/focus/list),
      windows (list/focus/min/max/snap), files (read/list/write inside allowed folders only), volume/mute,
      clipboard, `screen_state`, `elements` (numbered clickables), `press <n>`
- [ ] Port from old laptop-control (read only): `SendInput` helpers, kill-switch hotkey, rate limit
      (`crates/agent/src/screen.rs`), UI Automation walker (`ui.rs`), numbered marks (`marks.rs`)
- [ ] Screen state: WinEvent hooks (foreground, focus, name change) + UIA → short timestamped log, rotating
- [ ] Browser: Playwright MCP `--extension` (Playwright MCP Bridge) against the open Chrome/Brave; fallback to a
      Chromium with `--remote-debugging-port`; page snapshot → compact text cards
- [ ] AGENTS.md + skills final: local MCPs first, numbered-element flow, memory files
- [ ] Commit `phase 3`

**Test:** MCP protocol tests per tool (dry-run mode for input tools); `cargo test`; manual: "open Chrome",
"press 5", "what's on screen", "read this page" on a logged-in tab; check the screen log stays short.

### Phase 4 — Vision + full test + build
- [ ] `vision`: Ollama client; load model on session start, `keep_alive: 0` on stop
- [ ] Screenshots RAM-only: capture → describe → keep text → drop pixels; ≤3 images, last ~10 texts
- [ ] Use vision only when UI Automation returns too little
- [ ] End-to-end tests: voice → brain → laptop MCP; voice → browser MCP; vision describes the screen; Fast-mode
      latency numbers (speech start → action) written to the report
- [ ] NSIS installer (`npm run tauri build`)
- [ ] Commit `phase 4`

**Test:** `tests/` scripts drive each chain with recorded audio; check `ollama ps` is empty after a session ends;
check no image file appears on disk during a session; install the NSIS build on this machine and run it.

---

## 4. Risks and open questions

| # | Risk | Plan |
|---|---|---|
| R1 | whisper.cpp from Rust (`whisper-rs`) needs CMake + LLVM/clang to build; neither is installed. | Phase 2 start: choose (a) install CMake + LLVM (system software → owner's OK), (b) run a prebuilt whisper.cpp server/stream exe as a child process, or (c) faster-whisper in a local Python venv inside this folder. Recommendation: (b), no build tools and GPU-capable. |
| R2 | "Antigravity's own live voice" for Standard mode: `agy` has a `mic-serve` command but no documented way for another app to use its voice. | Investigate in Phase 2; if not usable, Standard mode uses Whisper on the full sentence. |
| R3 | `agy` also loads the owner's global MCP servers (several remote ones) from the user profile, not only this folder's. Slower start, and breaks "local only". | Phase 2: check whether `--settings` or a separate config dir can limit it to `.agents/mcp_config.json`; otherwise document and ask. |
| R4 | Playwright extension mode needs the "Playwright MCP Bridge" extension installed and approved in Chrome/Brave. | Owner installs it once; CDP fallback otherwise. |
| R5 | Ollama is not installed (system software). | Ask the owner before Phase 4 installs anything. 6 GB VRAM fits Qwen3-VL-4B at 4-bit (~3 GB) next to Whisper. Exact Ollama tag to confirm. |
| R6 | UI Automation is thin in some apps (games, canvas apps, some Electron). | Vision fallback (Phase 4). |
| R7 | Elevated (admin) windows cannot be driven from a normal process (Windows UIPI). | By design; Kairo never asks for admin silently. |
| R8 | Fast mode acting on a mis-heard partial. | Only safe idempotent actions on partials; dedupe per utterance; everything else waits for the final text. |
| R9 | Unsigned installer → SmartScreen warning; input-injection code can trip antivirus heuristics. | Accept for personal use; code signing is a later decision. |
| R10 | Mac later: UIA, SendInput and WinEvent are Windows-only. | Keep OS code behind a small trait in `mcp-laptop` (`platform::windows`, `platform::macos` later). |

---

## 5. Extension points (not built now)

WhatsApp, screen-sharing mode, video editing and the remote "driving" bridge are **not** built. Room is left for
them:

- New capabilities arrive as **another local MCP server** listed in the two MCP configs, plus a skill file.
- The session takes commands through one internal command type, so a remote bridge can later be one more
  *source* of commands next to the mic, without touching voice or brain.
- Vision takes frames from a `FrameSource`; a screen-share source can be added beside the screenshot one.

---

## 6. Safety rules (apply to every phase)

- No deletes outside `C:\Development\kairo`. File tools only work inside folders the owner allows.
- Ask the owner before anything that needs admin, installs system software, or touches the old
  `C:\Development\laptop-control` (read-only reference).
- Kill-switch hotkey stops all input injection immediately.
- Local commits only; never push.
