---
default: minor
---

# `zeaburctl lint` and the web interface name the same problems

`zeaburctl lint` now lists the problems that the web interface lists, each cause once, in sentences instead of keys such as `diagnosis.crashLoop.cause.exitCode`. It also finds domains that don't work, and servers and components that are down.

Two things change for scripts. `lint` exits with `5` when it found nothing worse than advice but couldn't check everything. Before, that was `0` for a read the cluster refused and `3` for one that failed. In the JSON output, `problem` replaces `diagnosis`; the old fields are in `problem.diagnosis`.

Problems are also judged better:

- A database whose disk holds only a part of its data directory counts as one that can lose data. A Postgres that sets `PGDATA` is judged by that directory.
- A domain that one Gateway serves is no longer shown as failed because another Gateway refuses it.
- Zeabur OSS suggests another port only when the image declares exactly one other.
- A service that ran out of memory once and runs again comes after services that are partly down.
