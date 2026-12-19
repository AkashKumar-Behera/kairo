---
name: local-first
description: Pick the fastest local tool for any laptop or browser request. Use on every request before choosing a tool.
---

# Local first

Phase 3.

1. Can `kairo-laptop` do it (apps, windows, input, files, volume, screen state)? Use it.
2. Is it inside a browser tab? Use `playwright` (extension mode, the owner's open browser).
3. Still cannot see what is on screen? Use vision (Phase 4).

Never use `run_command` / `Start-Process` for apps, sites, files or settings: the shell is sandboxed and has no
effect on the owner's screen. Do not call a remote tool, web search, or open a fresh browser profile when one of the above works.
If a local tool fails, say what failed in one line, then try the next option.
