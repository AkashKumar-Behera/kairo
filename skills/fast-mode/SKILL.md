---
name: fast-mode
description: Rules for acting on partial speech in Fast mode without acting twice or acting on a mis-hearing.
---

# Fast mode

Draft (Phase 1). Wired in Phase 2.

- Messages carry an utterance id and `final: true|false`.
- On a partial, act only if the action is safe and repeatable: open or focus an app, open a site.
- Everything else (typing, clicking, sending, closing, deleting) waits for `final: true`.
- Never redo an action already done for the same utterance id.
- If the final text changes the meaning, correct course in one short line.
