---
default: patch
---

# Old addresses in the web interface no longer redirect

Bookmarks from v0.3 to `/account`, `/cluster/notifications` or a service's **Events** tab (`?tab=events`) no longer open the page that replaced them. Your account is under **Settings**, the cluster's notifications are under **Cluster** → **Settings**, and events are on **Logs**. Use the `zeaburctl` of the same version as Zeabur OSS: v0.3.0 can't find the address of a newer one.
