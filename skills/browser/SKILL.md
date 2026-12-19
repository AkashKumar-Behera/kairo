---
name: browser
description: Read and act on pages in the owner's already-open Chrome or Brave through the local Playwright MCP (extension mode).
---

# Browser

Phase 3.

- Use the owner's open browser (logged-in tabs) via Playwright MCP extension mode. Do not start a new profile.
- Read pages as structured text (accessibility snapshot → short cards: title, key fields, links, buttons).
  Never read a page by moving the mouse.
- Prefer navigating by URL or by element reference over screen coordinates.
- Sending, posting, buying, submitting forms: ask the owner first.
- To open a site, use `kairo-laptop` `site_open` (it brings the browser to the front); use playwright to read or
  act inside the page.
- If the extension is not connected, say so in one line. The owner can switch Kairo to the remote-debugging
  browser (Settings → Browser), which needs Chrome started with `--remote-debugging-port=9222`.
