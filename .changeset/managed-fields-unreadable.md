---
default: patch
---

# Field ownership that does not read is reported

A `managedFields` entry with a field key that does not parse used to count as owning nothing. Now a plan that depends on it is refused and names the problem, and the timeline lists the error.
