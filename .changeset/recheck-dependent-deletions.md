---
default: patch
---

# A service deletion stops when what it takes is now used elsewhere

Before it deletes anything, an apply that deletes a service with what only it uses makes the plan again. If another service started to use one of those objects after the review, or the lists that show who uses them can no longer be read, the apply is refused and asks for a new review.
