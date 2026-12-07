---
default: patch
---

# The web interface reads repository addresses, size presets and field owners' tools from the server

- `GET /api/v1/git/repository?url=…` reads a repository address as Zeabur Builder does: its host and path, the SSH host of a deploy key, whether Zeabur pins that host's keys, the `ssh-keyscan` command, the page where GitHub or GitLab takes a deploy key, and the user name for an access token. It answers `422` for an address Zeabur Builder does not take.
- `GET /api/v1/service-sizes` gives what each instance of a small, medium or large service reserves and may use, from the same values the plan writes.
- A plan's field owners name the tools that write the field again (`reappliers`: Helm, Argo CD, Flux or kubectl).
- The OpenAPI document no longer has the `GitRepositoryHost`, `GitRepositoryPathSegment`, `GitUrlScheme` and `PinnedGitHost` schemas.
