---
default: patch
---

# One short zeabur-oss skill replaces the zeabur and zeabur-install skills

`npx skills add zeabur-oss/zeabur` now adds one skill, `zeabur-oss`. It tells a coding agent that Zeabur OSS is Kubernetes, how to sign in as you and check its rights, and the rules it follows, and links to the Markdown pages of the Zeabur OSS, Zeatend and Zeabur Identity docs for each task. The prompt in "Let an agent install for you" now installs the skill first.

If you added the old skills, remove them with `npx skills remove zeabur zeabur-install`.
