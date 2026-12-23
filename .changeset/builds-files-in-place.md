---
default: patch
---

# Builds are in Deployments, and a replica's terminal and files are on its row

**Deployments** shows what runs now, what is being built, where the source comes from and what came before, so a build and the version it became are one entry. **Terminal** and **Files** moved from the top of the page to each replica in **Overview**. **Auto-deploy new builds** is under **Settings**, **Build**.

The terminal panel has one header row: the open terminals on the left, the replica and its controls on the right. When a container has no shell, or a shell ends, the panel says so and offers the next step. A screen reader now reads terminal output, and names repeated buttons such as **Copy** and **Show details** by what they act on.
