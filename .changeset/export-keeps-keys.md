---
default: patch
---

# Applying a component's export again keeps its keys

`zeaburctl components export` no longer puts passwords and keys into the file. It prints the `kubectl create secret` commands that make them, to run once before the first install. Before, applying the file a second time replaced a key with a placeholder, and Velero could no longer read its backups.
