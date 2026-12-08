---
default: patch
---

# Skills for agents that run Zeabur OSS

`npx skills add zeabur-oss/zeabur` installs two skills into Claude Code, Codex or another agent: `zeabur-install` installs Zeabur OSS by following its docs, and `zeabur` deploys and changes things with `zeaburctl templates export` and server-side `kubectl apply`, showing you `kubectl diff` first.
