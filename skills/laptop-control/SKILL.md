---
name: laptop-control
description: Control apps, windows, mouse, keyboard, files and volume through the local kairo-laptop MCP, including "press <number>".
---

# Laptop control

All through `kairo-laptop`. Never through `run_command` / `Start-Process` (sandboxed: no effect on screen).

- Apps: `app_open {name}` focuses it if already open, else starts the exact exe from the Start Menu / registry list
  and waits until its window is in front. `app_close {name}` closes politely; if it is still open it is asking to
  save: tell the owner, do not force it.
- Sites: `site_open {target}` ("youtube" or a URL) opens in the default browser and brings it to the front.
- Windows: `window_list`, `window_focus`, `window_minimize` / `window_maximize` (empty query = the owner's front
  window, never Kairo's own), `window_restore`, `window_close`.
- "press 5": `element_press {n}` uses the latest `screen_elements` list. Refresh with `screen_elements` after any
  window change. Typing into a field: `element_type {n, text, submit}`. Never passwords.
- Mouse/keys only when no element fits: `mouse_click {x,y}`, `key_press {keys:"ctrl+s"}`, `type_text {text}`.
- System: `volume {level}|{mute}`, `brightness {level}`, `radio {radio:"wifi"|"bluetooth", on}`, `laptop_health`.
- Files: `file_search {query}` covers every drive (fast index); `file_read`, `file_list`, `file_open`. Changes:
  `file_write`, `file_move`, `file_delete {paths, permanent}` ask the owner through Kairo themselves.
- Undo: `undo_last` reverses Kairo's last reversible action (volume, window, move, recycle-bin delete, new file).
