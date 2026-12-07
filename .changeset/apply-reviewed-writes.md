---
default: patch
---

# A project change applies exactly the writes you reviewed

- Applying a project change sends back the writes the plan showed, and Zeabur OSS writes those. A review no longer runs out after ten minutes, and the plan dialog no longer counts down.
- Before it writes, Zeabur OSS checks that every write stays in the project and dry-runs each one. When the project gets a new namespace, the writes inside it are dry-run once the namespace exists.
- When the answer to a write is lost, the problem names that write as unknown instead of guessing whether it was written.
- Each write that was applied now reports its uid and generation along with its resourceVersion.
- `POST /api/v1/projects/{project}/apply` takes `changes` and `writes` instead of `token`. The plan answer has no `token` or `expiresAt`.
- kube-apiserver now names a new tools pod. The plan shows the start of its name, and the apply answer gives the full name. The `toolsPod` warning has no `pod` field.
- Applying refuses with `409` when Helm, Argo CD or Flux took a field the plan writes after the plan, and when a project deletion finds a database the plan did not show.
