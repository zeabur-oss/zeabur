---
default: patch
---

# One short zeabur-oss skill replaces the zeabur and zeabur-install skills

`npx skills add zeabur-oss/zeabur` now adds one skill, `zeabur-oss`. It tells a coding agent which tool's guide to run: `zeaburctl guide`, `zeatend guide` or `zeabur-identityctl guide`. The steps come from each tool, so they match its version. The prompt in "Let an agent install for you" now installs the skill first.

If you added the old skills, remove them with `npx skills remove zeabur zeabur-install`.
