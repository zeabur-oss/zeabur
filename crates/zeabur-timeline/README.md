# zeabur-timeline

What changed, and what went wrong, in a service or a project, newest first, assembled from what
the cluster keeps: releases, each field manager's last write, warnings folded by reason and
containers that stopped. It reads nothing itself; the caller passes the snapshot, the events and
the release history it read, and gets the entries back (`of_workload`, then `newest`).
