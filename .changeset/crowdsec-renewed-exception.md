---
default: patch
---

# Unblocking an address again never blocks it in between

When you select **Unblock** for an address that CrowdSec already lets through, the old exception stays until the new one is saved. If the change stops halfway, the address is still let through. The exceptions are now in two CrowdSec allowlists, `zeabur` and `zeabur-2`.
