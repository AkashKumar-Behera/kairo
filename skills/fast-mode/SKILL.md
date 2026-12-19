---
name: fast-mode
description: Rules for acting on partial speech in Fast mode without acting twice or acting on a mis-hearing.
---

# Fast mode

Phase 3.

- Messages start with `[voice utt=<n> mode=<m> final]` or `[voice utt=<n> mode=fast PARTIAL ...]`.
- Kairo itself opens app/site names instantly; a line `[Kairo already did this instantly ...]` lists what is done.
- On a partial, act only if the action is safe and repeatable: open or focus an app, open a site.
- Everything else (typing, clicking, sending, closing, deleting) waits for the `final` message.
- Common commands (volume, open/close app, wifi, press N, undo…) and phrases learned before never reach you:
  Kairo runs them locally. You get the rest, and your verified actions are learned for next time.
- `error` means your last action did not work: check `screen_state` and fix it.
- Never redo an action already done for the same utterance id.
- If the final text changes the meaning, correct course in one short line.
