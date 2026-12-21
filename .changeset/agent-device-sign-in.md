---
default: patch
---

# An agent signs in as you with a device code and checks its rights first

The chart's `kubectl` client now also accepts the device code grant, so a coding agent can sign in to the cluster with your own account: kubelogin prints an address, you open it and approve, and you never give the agent your passkey or a token. "Let an agent sign in as you" in "Connect from your computer or CI" shows the kubeconfig and a prompt.

`zeaburctl guide check` and the `zeabur-oss` skill now tell the agent to run `kubectl auth whoami` and `kubectl auth can-i --list` before the first change and report who it is, the cluster, the project and its rights. It stops when you named no context and the kubeconfig has more than one, and when its rights do not cover the task.
