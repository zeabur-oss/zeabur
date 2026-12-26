---
default: patch
---

# Backups, replicas and jobs show their real state

Several pages and commands could say that something was fine, or wrong, when it wasn't:

- **Backups.** A Velero schedule or backup that leaves out some kinds of objects no longer counts as a backup of the project or of its volumes. A volume counts only when the backup takes its files, its pods and its claim. When a backup selects objects by label, by a resource policy or by a name pattern, only Velero knows what is in it. The project's page then says that Zeabur OSS can't tell, unless another backup schedule covers everything. The list of times you can restore a project to, and the review of a project deletion, follow the same rule.
- **Replicas.** A replica that waits for its readiness gate, or that is being deleted, no longer shows as ready.
- **StatefulSets.** One with the `OnDelete` update strategy no longer counts as ready while its replicas aren't.
- **Jobs.** A Job that succeeded on a later try shows as completed, not as failing.
- **Events.** A service, a database and an object store show their own events also in a busy project. Before, a warning could be missing when the project had more than 100 newer events about other things. `regarding` in `GET /api/v1/projects/{project}/events` now takes several objects, separated by commas.
- **Building from a folder.** When you choose a second folder before the first one is read or uploaded, the second one is built. An upload that gets an answer Zeabur OSS can't read now stops with a message. Before, it never ended.
- **Port forwards.** When a Service has the same port number for UDP and TCP, `zeaburctl` forwards the TCP one. It says so when the port has no TCP.
