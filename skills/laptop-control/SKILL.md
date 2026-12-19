---
name: laptop-control
description: Control apps, windows, mouse, keyboard, files and volume through the local kairo-laptop MCP, including "press <number>".
---

# Laptop control

Phase 2 tools: `app_open {name}`, `app_list {query}`, `site_open {target}`. The rest arrives in Phase 3.

- Open / focus / close apps by name. Check `memory/apps.md` for the owner's names first.
- Prefer app and window tools over mouse clicks. Prefer `elements` + `press <n>` over raw coordinates.
- "press 5": use the number from the latest `elements` list; refresh it if the foreground window changed.
- Typing: focus the target first, then type. Never type passwords or codes.
- Files: only inside allowed folders. Ask before delete, overwrite or move.
- Closing a window with unsaved work: ask first.
