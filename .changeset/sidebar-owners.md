---
default: patch
---

# The sidebar folds workloads under the objects that made them

Inside each role group, the project sidebar lists the objects at the top of each controller chain. A K8up `Schedule` now shows under 批次工作 as `Schedule db-data`, with its Backup and Prune runs folded under it, newest first. Each run shows its kind and age, older runs are dimmed, and the Schedule's dot shows the newest run of each kind. A service page made by another object names the chain under **Created by**, for example `Prune db-data-prune-drhxr ← Schedule db-data`, and each name opens that object on the Objects page. A CronJob and its runs look as before.
