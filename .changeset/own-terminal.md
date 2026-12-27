---
default: minor
---

# Terminals open in your own terminal app in Zeabur Desktop

In Zeabur Desktop, a terminal of a service, a database or a server now opens in a terminal app on your computer, in the cluster of the window. Choose the app in **Settings**, or leave it on the system default. This needs `kubectl` on your computer.

Server terminals now use `kubectl debug node/<node>` with your own permissions, in place of a namespace that Zeabur kept for them. In a cluster they still open at the bottom of the page. In `zeaburctl ui` the page shows the command to copy.

Server terminals from earlier versions ran in the `zeabur-node-shell` namespace. Nothing uses it now, so you can delete it with `kubectl delete namespace zeabur-node-shell`.
