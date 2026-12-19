---
name: screen-understanding
description: Work out what is on screen from the screen-state log and UI Automation, using vision only as a last resort.
---

# Screen understanding

Draft (Phase 1). Screen state arrives in Phase 3, vision in Phase 4.

1. Read the latest entries of the screen-state log (`screen_state` tool / `memory/screen-log.jsonl`).
2. Need clickable things? Call `elements`; it returns numbered items the owner can say ("press 5").
3. Only if UI Automation gives too little (game, canvas, image, video): ask vision for a description.
   Vision keeps text only; never ask to save a screenshot.
