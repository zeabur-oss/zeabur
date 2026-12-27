---
default: patch
---

# The installation finishes on a server that can't reach Let's Encrypt

The Job `zeabur-components`, which installs cert-manager, is done once cert-manager runs and its issuers are created. Before, it also waited until Let's Encrypt had accepted the cluster. On a server without public access, or while Let's Encrypt limited new accounts from your address, it was still trying after an hour and a half, even though cert-manager was running.
