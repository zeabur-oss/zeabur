---
default: patch
---

# Connect to a database from your computer with kubectl

- **Connect from outside the cluster** on a database page now shows the `kubectl port-forward` and `kubectl get secret` commands with the database's own namespace, Service, Secret and key, and the connection string on `127.0.0.1`. They work in PowerShell, zsh and bash, so you can open the database in TablePlus or DBeaver from Windows too.
- `zeaburctl connect` is removed. Use `kubectl -n <project> port-forward svc/<service> <local port>:<port>`, as the database page shows. [Connect from your computer or CI](https://oss.zeabur.com/docs/zeabur/deploy/from-outside) has the steps.
