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
- [x] Whisper runtime: prebuilt whisper.cpp **CUDA** build (`whisper-server.exe`, release b5907) in `models/whisper/`,
      models `ggml-base.en-q5_1.bin` (English) and `ggml-small-q5_1.bin` (Hindi + English), switchable in Settings
- [x] `voice`: mic capture (cpal/WASAPI → 16 kHz), energy VAD, whisper-server child process on a loopback port,
      partials + stable-prefix ("local agreement") + final; mic and model exist only while a session is on
- [x] `brain`: warm `agy` (stream-json, gemini-helium-low, effort low) spawned per session in this folder, primed
      with one short turn; NDJSON in/out parsed into thinking / text / tool / turn-done events; killed (whole
      process tree) on stop
- [x] Standard mode: Whisper on the full sentence (0.8 s silence) → brain. Antigravity's own live voice is not
      usable from another app (see R2), so it is not wired
- [x] Fast mode: partials every 0.3 s, 0.45 s end-silence; local instant path opens app/site names from the stable
      partial with no model call; the brain then gets the sentence plus "already did: …"; optional early partial
      to the brain (Settings, off by default)
- [x] `mcp-laptop` gains `app_open`, `app_list`, `site_open` (Start-menu app index + site list + memory files)
- [x] UI: mic button with live level ring, live transcript (stable words bright, unstable tail dim), instant-action
      chips with timing, streamed brain replies, status line, Activity log, Settings (mode, early partials, mic,
      speech model/language, GPU, Kairo folder); start/stop shortcut (first free of Ctrl+Alt+Space, Ctrl+Alt+K,
      Ctrl+Shift+Space)
- [x] Windows job object: whisper-server, agy and agy's MCP servers die with Kairo, even on a crash
- [x] Test hooks: `KAIRO_AUTOSTART`, `KAIRO_TRACE`, `KAIRO_MIC=file:<wav>`, `KAIRO_MODE`; `tests/make-fixtures.ps1`,
      `tests/e2e-voice.ps1`, `cargo run -p kairo-voice --example voice_probe`
- [x] Commit `phase 2`

**Test:** `cargo test --workspace`; `npm run check`; `tests/e2e-voice.ps1 -Clip open_notepad -Mode fast`
(instant path) and `-Clip question -Mode standard` (brain); manual with the real mic (see the Phase 2 report).

Measured on this laptop (recorded clips): Whisper GPU ≈ 0.1 s per partial; "Open Chrome and …" stable at +1.3 s
of a 2.3 s sentence; "Open Notepad" opened at +1.3 s from speech start, no model call; brain cold start ≈ 11–12 s
(hidden by pre-warming); warm brain turn ≈ 2–3 s, ≈ 5–6 s when it calls an MCP tool.

### Phase 3 — Real actions, agy wrapper, safety, diary

`[x]` built and tested for real · `[~]` built, not (fully) tested for real (reason in the note)
**A. Phase 2 bugs (from the owner's test)**
- [x] Apps "opened" but no window appeared / stayed behind: find the cause; launch the exact exe in the owner's
      session, outside Kairo's job object, then bring the window to the front
- [x] Verify every action before saying "done" (window exists and is in front, volume really changed, …)
- [x] Hinglish: no random language detection; Hinglish (Roman) = multilingual model + English decoding + Hinglish
      prompt; Hindi = `hi`; English = base.en
- [x] Speed (15–35 s replies): local router + diary for common commands (no model), fewer brain round trips
- [x] "Access is denied" on first Start-Process: find and fix the cause
- [x] `/usage` and other slash commands work (through the interactive agy wrapper, C)

**B. Real actions (`kairo-mcp-laptop`, local stdio, shared with the app as a library)**
- [x] Apps: index from Start-menu shortcuts (resolved to the exact exe) + registry App Paths + Store apps; open /
      close / focus; launched in the owner's own session so drives and OneDrive work
- [x] Windows: list, focus, close, minimise, maximise, restore
- [~] Mouse and keyboard (SendInput, ported from laptop-control) with kill switch and rate limit — *built + unit tests; not driven live this phase*
- [~] System: volume (Core Audio), Wi-Fi and Bluetooth radios, brightness, battery and RAM — *volume tested live; brightness / Wi-Fi / Bluetooth not toggled in tests*
- [~] Files: read / list / search anywhere; fast index (NTFS MFT via USN enumeration when elevated, parallel
      directory walk otherwise); edits and deletes only through the rules in D — *walk index tested; MFT path needs the admin helper (not installed)*
- [~] Screen state: WinEvent focus/foreground hooks → short timestamped log; UI Automation element list of the
      front window, numbered, "press 5" — *focus log tested; numbered elements / "press 5" not tested live*
- [~] Browser: Playwright MCP `--extension` against the open Chrome/Brave; CDP fallback; page → text cards — *configured; not tested live this phase*
- [~] Coding tasks: open a terminal in the folder and run Claude Code or Antigravity CLI with the prompt; report
      when it finishes; default tool in Settings — *built; not run for real*
- [x] AGENTS.md + skills: local MCPs first; folder MCP configs list local servers only

**C. Standard mode = Kairo's wrapper around the interactive Antigravity CLI**
- [x] agy runs interactive in a hidden real terminal (ConPTY); show/hide it in the UI
- [~] Live voice (`/voice live`) in that terminal; both sides' text mirrored into the Kairo chat — *terminal + mirror of typed turns tested; live voice not tested (no mic tests without the owner)*
- [~] Mic button: start (mic on); click again = mute/unmute (F6); red square = end (F7); mute state read back
      from the CLI so a manual F6 keeps the button in sync; same buttons in Fast mode — *built; F6/F7 not tested (needs the live mic)*
- [x] Slash commands: list read from the CLI's own help, searchable palette on "/", runs in the terminal
- [x] CLI screens turned into UI (usage → bars), JSON if the CLI offers it, else parsed text, else raw text;
      full-screen views are read then closed with Esc automatically; Refresh button
- [x] Every command run once for real and the UI built from the real output (no guessed formats)
- [x] Helium, effort low by default

**D. Permissions and safety**
- [~] Admin helper (highest-privilege scheduled task + named pipe): auto-yes only for allow-listed winget IDs /
      verified signatures; anything else is described, asked, and run by the helper after the owner's Yes
      (button or "yes / go ahead / haan"). Installing it needs one UAC prompt the owner approves — *built + unit tests; install needs the owner's UAC (Settings button)*
- [x] Delete: off by default (Settings); says what and how many, asks; a confirmed folder joins the delete allow
      list; Recycle Bin by default, "permanently" deletes in Rust
- [x] Delete / install confirmation popups still need the owner's Yes
- [x] Emergency stop word stops everything at once; undo log of recent actions ("wapas karo")

**E. Learning diary (SQLite)**
- [x] New phrase → brain; when the result is verified and the owner does not say "error", save phrase → exact
      tool calls; next time run them directly (offline too)
- [x] "error" → resend the last phrase + the error + screen state to the brain; replace the entry, mark old wrong

**F. Status bubble**
- [~] Small round always-on-top bubble while Kairo is minimised; live status; hidden from screen capture;
      click-through; Settings toggle — *built; not checked on screen*

**G. Offline basics**
- [~] Volume, open app, windows, etc. work offline via local Whisper + local router + diary — *router + diary run with no model (13-123 ms); not tried with the network off*

- [x] Commit `phase 3`

**Test:** `cargo test --workspace`, `npm run check`, MCP protocol tests per tool, e2e clips, and a real run of each
part on this laptop (results in the Phase 3 report).

### Phase 3.5 — Speed, polish and the owner's test findings (20 Dec 2026)

From the owner's first real use of Phase 3. Starts when the owner says "proceed".

**Done already**
- [x] Accounts tab: each Antigravity account has its own folder and file sign-in (`AGY_CLI_FORCE_FILE_TOKEN_STORAGE`), so
      signing in elsewhere never signs Kairo out; Connect / Sign in / Use this / Rename / Remove; three accounts signed in
- [x] Usage bars show what is LEFT ("22% left", "Resets in 13h 27m"), like the Antigravity app
- [x] Start-up "state not managed" warning: the window asks again until the app core is ready

**Speed (the main goal: daily commands without the brain)**
- [x] Big local list (~150 sites, ~50 Hinglish app names; search on YouTube/Google/Amazon/…; keys like enter, new tab, back): popular sites (Instagram, Facebook, YouTube, …), many apps and common commands, with Hinglish
      names; unknown names searched locally (Start menu, installed apps, bookmarks) before the brain
- [x] Typing: "type …" writes into the focused box locally; "enter" separately
- [~] Clicks: "first video" (`element_pick`, unit-tested; not yet tried on a live YouTube page), "fifth link", "press 5" run locally from the numbered element list
- [~] Playwright: store page opened for the owner; Kairo leaves Playwright out until the extension is found. The "Playwright MCP Bridge" extension is NOT installed in Chrome or Brave (checked 20 Dec), which is
      why the brain's Playwright attempts fail. Open its official store page, the owner clicks Add once, then connect
      and test; until then the brain skips Playwright instead of trying it first
- [x] Parallel work with the three accounts (e2e: 2 extra agents warm in ~8 s; "7 times 6 aur rust kya hai" ran on two agents): a light dispatcher splits "open X, open Y, then do Z" into tasks and gives
      each to a free account's agent; tasks that depend on each other stay in order on one agent; tasks that move the
      mouse, keyboard or focus run one at a time (one screen); independent ones (search, files, web) run together;
      results joined into one short reply. The dispatcher only routes, it does not talk
- [ ] Dictation (needs the owner's live mic, not tested by Kairo): Fast mode keeps local Whisper (it hears sentences while the owner is still talking). Test agy's
      `/voice dictate` (writes what is said, does not speak) for Standard mode and plain dictation, and compare its
      Hinglish accuracy with Whisper
- [~] Brain: kept warm, shorter priming, Playwright skipped when missing; short prompt, tools preloaded, no failed Playwright attempt first
- [~] Learned phrases replay (element_pick, app_close_all now replayable) from the diary (strengthen what exists)

**Show mode (owner's idea, 20 Dec): Kairo works visibly, like a person, on a second display**
- [~] An animated Kairo cursor (built; Settings → Show mode; not yet watched on screen) (its own overlay, not the real mouse) glides to the target in a human-like curve,
      shows the click, then the action happens; e.g. "open Chrome": desktop → cursor moves to Chrome → click
- [~] Runs on a second display: Settings → "Open apps on the second display" moves what Kairo opens there. Adding the Parsec virtual monitor itself is still the owner's step (Parsec app). Runs on a second, virtual display so the owner keeps using the laptop screen. Found: "Parsec Virtual Display
      Adapter" is installed and working, but no virtual monitor is active now (only DISPLAY1 1536x864); Kairo adds or
      uses it, opens/moves its windows there, and the owner can look at it any time
- [x] Windows has ONE real mouse and keyboard: on the second display Kairo acts through UI Automation (press, type
      without moving the real mouse) and only animates its own cursor; steps that truly need the real mouse say so,
      take it briefly and give it back
- [x] A Settings switch: Show mode on (animated, slower by ~0.5–1 s per step) or off (instant, default for Fast mode)

**Speech**
- [x] Correction list (+ owner's own `memory/corrections.md`) for words Whisper mishears ("uses"/"users" → "usage", "Cairo" → "Kairo")

**Standard mode**
- [~] Live button starts the live call (`/voice`, no duplex at start; superseded by the session-from-chat design below; needs the owner's live mic to confirm)
- [~] Red button sends Esc (F7 fallback; live call not tested by Kairo) (agy 1.6 hangs up with Esc)
- [x] Settings: voice (speaker list read from agy, e.g. Arlo, Fola, Cleo) and reply language (Hinglish via instructions)
- [x] Replies shown in the popup / bubble in both modes, also when another window is in front
- [x] Chat mirror (e2e: one owner line, one reply): no duplicates, no hidden blocks (`<voice_instructions>`, `<talker_agent_context>`), no terminal
      noise (token counts, tool lines, lone ">"), owner's lines never labelled "Kairo"
- [x] Slash commands typed in Fast mode (/usage and "usage dikhao" work in Fast) go to agy as commands, not as plain text
- [ ] Later: talk to agy through `agy acp` (structured protocol) instead of reading the screen

**UI**
- [x] Loading screen (e2e: account, agent, apps, mic steps) while the app starts and the agent connects: steps (app core, account check, agent, microphone)
      with spinner / tick, the failing step in red with its reason, disappears when ready
- [x] Settings page fills (fixed after the owner's screenshot) the window (bottom half was empty); usage panel pushes the chat down instead of covering it

**Behaviour / memory**
- [x] Persona (AGENTS.md §2b): "Who are you?" → "I'm Kairo" once; creator: "Google made Antigravity; Akash made it his own assistant, Kairo"
- [x] Weather (AGENTS.md): open the search in Chrome first, then read the result aloud
- [x] "Close all apps" (`app_close_all`) closes all apps (asks first when there is unsaved work)
- [~] Brain waits for its tools (AGENTS.md rule) before answering (never "kairo-laptop is not available")

#### After the phase 3.5 commit (owner's test findings, 20 Dec 2026)

- [x] Settings/Accounts/Activity fill the window and are centred (hidden toggle checkboxes stretched the window)
- [x] Stopping a session froze the app (parallel agents stopped under the session lock) — fixed
- [x] Chat redesign: bubbles (owner right, Kairo left), word-by-word replies, thinking dots, animated logo,
      terminal that looks like one; long terminal lines no longer push the chat off the window
- [x] "Stopped voice chat" (owner said bye / agy hung up) now ends the live state
- [x] Glowing screen frame while Kairo works (tool calls, browser steps), Fast and Standard; on/off in Settings
- [x] No `/voice duplex` at call start (agy: "Live mode isn't available"); a Duplex toggle appears during a call
- [x] Session starts from chat: the app opens with nothing running; a typed message starts the session and is
      delivered when the agent is ready; Live button (and Ctrl+Alt+K) starts the session plus `/voice`;
      Stop button interrupts a reply; End session in the toolbar
- [x] kairo-laptop: `get_clipboard` (no shell), `screen_text` (document text, page text, Windows OCR fallback),
      `screen_elements` numbers every control with `find` / `page` instead of a 120 cap
- [ ] Owner to try on the real window: Live call + Duplex, Stop button, glow in Fast mode, "pehla video",
      Show mode cursor, screen_text on Notepad, find on Amazon
- [ ] Better speech accuracy: try Whisper large-v3-turbo (int8, ~2 GB VRAM) for Hinglish; compare with today's model

### Phase 4 — Vision + full test + build
- [ ] `vision`: Ollama client; load model on session start, `keep_alive: 0` on stop
- [ ] Screenshots RAM-only: capture → describe → keep text → drop pixels; ≤3 images, last ~10 texts
- [ ] Use vision only when UI Automation returns too little
- [ ] Screen watch (owner's design, 20 Dec 2026): local Qwen3-VL ~4B on the RTX 4050 (6 GB VRAM, 4-bit ~3 GB). When the
      screen changes, wait ~0.5–1 s for it to settle, take ONE downscaled screenshot, describe it, keep the text in RAM
      (no pixels kept, nothing on disk). "What is on the screen?" answers at once from the latest text. Not a live
      stream (too heavy for the GPU). Measure the real time per screenshot on this laptop (hoped: 1–3 s)
- [ ] Screen-watch button with an on/off indicator: the owner switches it on for coding or demos and off for games;
      off = model unloaded, GPU free
- [ ] Skip private screens (password fields, sign-in pages, banking) and never send screenshots off the laptop
- [ ] End-to-end tests: voice → brain → laptop MCP; voice → browser MCP; vision describes the screen; Fast-mode
      latency numbers (speech start → action) written to the report
- [ ] NSIS installer (`npm run tauri build`)
- [ ] Commit `phase 4`

**Test:** `tests/` scripts drive each chain with recorded audio; check `ollama ps` is empty after a session ends;
check no image file appears on disk during a session; install the NSIS build on this machine and run it.

### Phase 3.75 — Kairo Remote: use Kairo from the iPad, Mac or another PC (owner's idea, 20 Dec 2026)

**Started 20 Dec 2026:**
- [x] Public GitHub repo: https://github.com/AkashKumar-Behera/kairo
- [x] Empty iPad client (`remote/ios`, SwiftUI + XcodeGen); GitHub Actions builds an unsigned `.ipa` (needs signing to install)
- [x] Mac DMG (universal, unsigned) built by GitHub Actions; screen reading, numbering, undo and opening apps say
      "Windows only for now" on the Mac
- [x] Kairo Remote page (`crates/remote`): Settings → Remote serves one page over Tailscale (and 127.0.0.1) with the
      chat and the live screen (WebRTC, H.264 via OpenH264, ~20 fps at 1600 px); Control: tap = click, hold = right
      click, drag, scroll, Mac/PC keyboard (Cmd = Ctrl); Screen n/m switches displays (virtual ones included);
      pairing token in the link's `#`, wrong token → denied. Tested on the laptop: video, chat, denied token.
      iPad uses Safari (no app, no 7-day signing).
- [x] macOS host: the Mac Kairo app serves the same page (ScreenCaptureKit via xcap, input via enigo); needs Screen
      Recording + Accessibility permission on the Mac. Built by Actions, not yet tried on a Mac.
- [ ] Public link (Cloudflare tunnel / own domain): signalling works through a tunnel, but video needs STUN and
      usually a TURN server (Cloudflare Realtime TURN) when not on Tailscale
- [ ] Faster capture/encode: DXGI capture and the GPU's H.264 encoder (NVENC / Media Foundation) for 30-60 fps
- [ ] Signing for the iPad (Apple ID or developer account)

Order agreed with the owner: Phase 3.5 → Phase 3.75 (Kairo Remote) → Phase 4 (vision). iPad install by sideloading
(free Apple ID, re-install every 7 days): the owner does this already.

Kairo keeps running on the home laptop. A Kairo client app on the iPad (or a Mac / Windows PC) talks to it over the
network, e.g. from college: what the owner says or types there runs on the laptop, and the replies, chat and the
virtual screen show in the client app.
- [ ] Laptop side: a remote endpoint in Kairo (WebSocket) with the same commands and events the desktop window uses
      (chat, voice text, status, usage, accounts, "asks"); paired devices only (a pairing code once, then a device key);
      confirmations ("delete this file?") appear on the client and the safety rules stay on the laptop
- [ ] Network: Tailscale (WireGuard inside, no router ports to open, works from college); reachable only inside the
      owner's tailnet
- [ ] Client app: the same React UI, built with Tauri v2 for iOS/iPadOS, macOS and Windows from one code base
- [ ] Screen inside the app: the laptop streams Kairo's virtual display (hardware H.264 on the RTX 4050, WebRTC) to the
      client; touch / mouse / keyboard on the client go back as input to that display only
- [ ] Voice in the client: the iPad mic sends audio to the laptop's Whisper (or text from the iPad's own dictation)
- [ ] Builds by GitHub Actions (macOS runner for iPad and Mac, Windows runner for Windows); not pushed anywhere until
      the owner says so
- [ ] iPad: unsigned build from Actions, the owner sideloads it

---

## 4. Risks and open questions

| # | Risk | Plan |
|---|---|---|
| R1 | whisper.cpp from Rust (`whisper-rs`) needs CMake + LLVM/clang to build. | **Solved (Phase 2):** prebuilt CUDA `whisper-server.exe` as a child process, owner-approved download into `models/`. |
| R2 | "Antigravity's own live voice" for Standard mode. | **Checked (Phase 2):** it exists only inside agy's interactive TUI (`/voice`, cloud speech); print/stream-json mode has no audio input and there is no API for another app. Standard mode uses local Whisper on the full sentence. Revisit if agy adds an audio input. |
| R3 | `agy` also loads the owner's global MCP servers (~35, several remote) on top of this folder's. Slower start (~30k prompt tokens), and breaks "local only". | **Confirmed (Phase 2).** `ANTIGRAVITY_APP_DATA_DIR` and `--no-server` do not isolate it. Mitigation now: AGENTS.md + priming allow only `kairo-laptop` and `playwright`. Real fix needs the owner: disable the globals with `agy mcp disable <name>` (global change) or a supported per-folder override. |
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
