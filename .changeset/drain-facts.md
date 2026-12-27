---
default: minor
---

# See what is on a server before you move its replicas, and try the move first

The maintenance drawer lists what is on the server: the disks that exist only there, the scratch space that is deleted with a replica, the disruption budgets that allow no replica to stop now, and the replicas that nothing starts again. **Do a dry run** lets Kubernetes check the move without moving anything. The drawer no longer forecasts what happens to each service.

- `kubectl drain` no longer gets `--delete-emptydir-data` on its own. Tick the box that names the services whose scratch space goes. Replicas that nothing starts again have a box of the same kind, which adds `--force`. **Move replicas** is disabled until you tick the boxes that are shown.
- While replicas leave a server, its page names their services. During maintenance it also lists the replicas that wait for a server, with the scheduler's reason and a link to the service.
- Removing a server also names a disk that exists only there when no replica uses it, such as the disk of a database scaled to zero.
- In the API, `GET /api/v1/cluster/nodes/{node}/drain` has a new answer, the removal's warning `localVolumes` is now `localDisks`, and a server no longer has `pinnedPods`.
