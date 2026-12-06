---
default: patch
---

# A build whose build engine did not start says so

When Zeabur Builder fails a run because buildkitd never started (reason `BuildkitdNotStarted`, Zeabur Builder v0.3.3 or later), the builds page says that the build engine did not start and that building again will not help yet, and opens the run's details, which give the cause. It used to say that the build was interrupted and to build again.
