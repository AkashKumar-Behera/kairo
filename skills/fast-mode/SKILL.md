---
name: fast-mode
description: Rules for acting on partial speech in Fast mode without acting twice or acting on a mis-hearing.
---

# Fast mode

Phase 2.

- Messages start with `[voice utt=<n> mode=<m> final]` or `[voice utt=<n> mode=fast PARTIAL ...]`.
- Kairo itself opens app/site names instantly; a line `[Kairo already did this instantly ...]` lists what is done.
- On a partial, act only if the action is safe and repeatable: open or focus an app, open a site.
- Everything else (typing, clicking, sending, closing, deleting) waits for the `final` message.
- Never redo an action already done for the same utterance id.
- If the final text changes the meaning, correct course in one short line.
