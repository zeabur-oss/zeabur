---
default: patch
---

# Every page agrees on what is wrong

Zeabur's server now decides how a service, its domains, its backups and the servers stand, and every page shows that answer. Pages used to work it out by themselves and could disagree:

- A service that works stays green when only one of its domains has a problem. The problem shows beside the domain.
- A failed cluster backup is red on **Home** too. A backup that failed for some items, or a paused schedule, is amber.
- The bars of a server turn amber or red at the same moment as the server's own warnings.
- A runtime alert about `web-api` no longer shows on the service `web`.
- In **Activity**, a crash of a service that works again is amber instead of red.

In the API, backups have one `state` with a `health` beside it. `serverAvailable` of the cluster's backups is gone: the verdict says `serverUnavailable` instead, and `partiallyFailed` is a verdict of its own. Diagnoses, routes, alerts and activity entries say what the pages used to guess: `address`, `settledByBrowser`, `waitsFor`, `service`, `severity` and `outOfMemory`.
