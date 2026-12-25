---
default: minor
---

# A server's maintenance shows facts and kubectl's dry run, not a forecast

You can no longer see a forecast of each service before the replicas of a server move. The drawer now lists what is on the server, namely the disks that exist only there, the scratch space that goes with a replica, the disruption budgets that allow no replica to stop now, and the replicas that nothing starts again. **Do a dry run** asks Kubernetes itself and moves nothing.

- `kubectl drain` no longer gets `--delete-emptydir-data` on its own. Tick the box that names the services whose scratch space goes. Without it, the command moves nothing while such a service is on the server.
- During maintenance, the server's page lists the services that still have replicas there, and the replicas that wait for a server with the scheduler's reason.
- Removing a server also names a disk that exists only there when no replica uses it, such as the disk of a database scaled to zero.
- In the API, `GET /api/v1/cluster/nodes/{node}/drain` has a new answer, the removal's warning `localVolumes` is now `localDisks`, and a server no longer has `pinnedPods`.
