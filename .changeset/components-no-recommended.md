---
default: patch
---

# Components no longer sorts the catalog into recommended and optional

- The catalog filter on **Cluster** → **Components** is **All** or **Installed**. The **Recommended** and **Optional** labels are gone, because the catalog no longer sets them.
- When a capability has no component yet, Zeabur offers the first one, by id, that runs on this cluster's distribution and Kubernetes version.
- `zeaburctl doctor` no longer warns about missing components. It still reports installed components that are behind their tested version.
