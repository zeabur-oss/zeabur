Rules for every task:

- Use the kubeconfig context the person names. If they name none and the kubeconfig has more
  than one, list them and stop until they choose. Pass it with `--context` to every `kubectl`
  command and to every zeaburctl command that reaches the cluster (`doctor`, `up`,
  `templates export`, `ui`).
- Before the first change, check who you are and what you may do, and tell the person:
  `zeaburctl guide check`. If your rights do not cover the task, stop.
- Sign in only with the kubeconfig the person set up. Never ask for a passkey, a password or a
  token.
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
