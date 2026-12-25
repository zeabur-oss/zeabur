---
default: minor
---

# The projects page shows what each project is doing

Each project is a card with its main domain, its state in words (such as "3 services have problems" or "Deploying api"), when it last changed, and the CPU and memory it uses now. A bar shows how much of the cluster that is, and the exact share appears on hover or keyboard focus. The list view has the same facts in a table. Projects can be ordered by what needs attention, last change, memory, CPU or name, and the search also finds a project by its domain. CPU and memory need metrics-server; without it, the page says so and links to where it can be installed.

The page now makes two requests in total. Before, it also read every project on screen in full.
