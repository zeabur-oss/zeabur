---
default: patch
---

# Two pages no longer say different things about the same problem

The state of the cluster's backups, a server's bars, a database's backups and a failed backup of a whole project have the same words and colour on every page that shows them. Home also says when Velero isn't running, since no backup runs then. The bar of a server's reserved CPU or memory turns amber at 90%, when the server's own warning appears, and is never red. The **Activity** menu of a project lists the same changes as its **Changes** page.

The same holds for domains. A domain without a DNS record is red wherever it shows, as it doesn't work. When one cause breaks several domains, each of them shows the problem on its own page. A domain behind a CDN that your browser reaches is no longer listed as a problem on the service's overview, and its page shows both where it points and that your browser reaches it. When no replica is ready, every address says so.
