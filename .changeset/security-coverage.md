---
default: patch
---

# See what a security check did not cover

- A service says **None found** only when the image of every container was scanned. Otherwise it names the containers that were not, and it says when the reports couldn't be read.
- CrowdSec is green only when it has checked visits and blocks attackers. All of its agents are asked, and the page says how many answered.
- A service that can access the server it runs on now says so in its settings, and no longer shows **Compatible**.
- An API token shows the rights it gets through a group.
