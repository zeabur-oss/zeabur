---
default: patch
---

# Editing one setting leaves the others as they are

Changing one field of a health check, such as its path, no longer resets the rest. HTTPS, headers, host, timeout, first delay and success limit stay as they were, and so do the timings when you switch to another kind of check. A command keeps its arguments: `sh -c 'a && b'` shows as you would type it in a terminal, and quotes keep words together.

Changing a container's CPU or memory no longer removes its limit for temporary disk space (`ephemeral-storage`).
