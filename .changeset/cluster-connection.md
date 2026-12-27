---
default: patch
---

# A slow or busy cluster is waited for, and changes are sent once

- Opening a terminal, a log stream or a forwarded port ends after 30 seconds without an answer. An open one stays open.
- When the cluster is busy, Zeabur asks again only for reads. A change is never sent a second time by itself.
- A kubeconfig that sets a proxy (`proxy-url`) is refused with that reason, in Zeabur Desktop and `zeaburctl`.
- A cluster without the Gateway API no longer shows its routes as unreadable.
