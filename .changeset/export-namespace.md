---
default: patch
---

# Component exports use the catalog namespace selectors

Remove the unused `--zeabur-namespace` flag from `zeaburctl components export`. Scripts that pass it now fail. Remove the flag and its argument to keep exporting the same objects.
