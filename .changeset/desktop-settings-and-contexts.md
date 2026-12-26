---
default: patch
---

# Zeabur Desktop opens the right cluster and keeps its settings

If a kubeconfig file or a context has `#` in its name, **Open** could open another cluster. It now opens the one you choose.

Zeabur Desktop also keeps the kubeconfig files you added if it stops while it saves its settings. If `settings.json` is damaged, the next change starts a new one and keeps the damaged file next to it as `settings-unreadable-<time>.json`.
