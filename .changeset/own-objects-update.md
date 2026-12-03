---
default: patch
---

# A component offers an update when Zeabur changes what it adds to it

When you install VictoriaMetrics or VictoriaLogs, Zeabur also adds objects of its own: the alert rules for notifications, and the network policy that lets Zeabur Proxy read logs. Before, a newer Zeabur never wrote these objects again. Now the component shows **Update available** on the Components page, and **Manage** writes the update. The notification rules use the same check.
