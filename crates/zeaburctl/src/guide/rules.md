Rules for every task:

- Ask the person which kubeconfig context to use. Pass it with `--context` to every `kubectl`
  command and to every zeaburctl command that reaches the cluster (`doctor`, `up`,
  `templates export`, `ui`).
- Before each write to a server or the cluster, show the person what changes, all of it, and wait
  for a clear yes.
- Never print a Secret's values or a token. `kubectl get secret -o yaml` and `-o json` show the
  values; use `kubectl describe secret`, which shows only the sizes. Give a one-time link, such as
  the admin link, only to the person, and never open it yourself.
- If an apply reports a field conflict, another manager owns that field. Stop and ask. Never add
  `--force-conflicts` yourself.

Zeabur OSS is Kubernetes: read, wait and check with kubectl, as `zeaburctl guide kubernetes`
shows. Start with `zeaburctl guide check`: it makes sure that zeaburctl matches the cluster. If Zeabur
OSS is not installed yet, start with `zeaburctl guide install`.
