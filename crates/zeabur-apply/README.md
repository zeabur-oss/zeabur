# zeabur-apply

The one executor of plans: it sends the writes a person reviewed, in the order of the plan, and
says what was made when it stops. It needs no HTTP router, so any client of `zeabur-kube` can use
it.

A plan returns each write as it will be sent (`ClusterWrite`). `review` dry-runs it as the person
and shows the object before and after as kube-apiserver answers. A write that needs an earlier one
made first can't be tried (`waits`), so the review shows what it sends. The apply takes the writes back and sends them as
the person, after `in_scope` checked that each is one the caller makes. A JSON Patch
carries a `test` of the `resourceVersion` or `generation` the plan read, so kube-apiserver refuses
an object that changed since the plan. A value the person never saw, such as a GitHub App's
private key, travels sealed (`Sealer`), bound to its object, its key, the person and an expiry.
A refusal becomes a problem that names the cause (`refusals`, `admission`) and holds no value of a
Secret (`redact`).
