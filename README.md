# Kairo

A voice-controlled laptop assistant for Windows (macOS later).

You press the mic (or a hotkey), talk, and Kairo does it: opens apps and sites, moves the mouse, types, reads
pages in your already-open browser, and, when it really has to, looks at the screen with a small local vision model.
Everything heavy (speech-to-text, vision) runs **locally and only while a session is on**.

| Part | What | Where |
|---|---|---|
| Desktop app | Tauri v2 + React + TypeScript | `src/` (UI), `crates/app/` (Rust shell) |
| Voice | Local Whisper (whisper.cpp), streaming partials in Fast mode | `crates/voice/` |
| Brain | Gemini Helium (low) through the Antigravity CLI (`agy`), pre-warmed per session | `crates/brain/` |
| Laptop MCP | Local stdio MCP: mouse, keyboard, apps, windows, files, volume, screen state | `crates/mcp-laptop/` |
| Browser MCP | Playwright MCP in extension mode (your logged-in Chrome/Brave), CDP fallback | `crates/mcp-browser/` |
| Vision | Qwen3-VL-4B via Ollama, RAM-only screenshots | `crates/vision/` |

See [PLAN.md](PLAN.md) for the architecture and the four build phases, and [AGENTS.md](AGENTS.md) for the rules the
model follows.

## Requirements (Windows)

- Rust (stable, MSVC toolchain) and the Visual Studio C++ Build Tools
- Node.js 20+ and npm
- Microsoft Edge WebView2 runtime (ships with Windows 11)
- Antigravity CLI (`agy`) signed in, for the brain (Phase 2)
- Later phases: Ollama (vision), the Playwright MCP Bridge browser extension

## Run

Speech needs `models/` (git-ignored): `models/whisper/Release/whisper-server.exe` (whisper.cpp CUDA build b5907)
plus `models/ggml-base.en-q5_1.bin` and/or `models/ggml-small-q5_1.bin`.

```powershell
npm install
npm run tauri dev
```

Start/stop a session with the mic button or the shortcut shown in the status line (Ctrl+Alt+Space, or Ctrl+Alt+K
if Space is taken).

## Test

```powershell
npm run check        # TypeScript type check + frontend build
cargo test --workspace
powershell -File tests/e2e-voice.ps1 -Clip open_notepad -Mode fast   # recorded clip -> Whisper -> instant path
powershell -File tests/e2e-voice.ps1 -Clip question -Mode standard   # recorded clip -> Whisper -> brain
```

## Build an installer (Phase 4)

```powershell
npm run tauri build   # NSIS installer under target/release/bundle/nsis
```

## Not built yet (on purpose)

WhatsApp, screen-sharing mode, video editing, and the remote "driving" bridge. The code leaves room for them
(see "Extension points" in PLAN.md) but none of it exists yet.
