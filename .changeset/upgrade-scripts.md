---
default: minor
---

# Upgrade from v0.3 with small scripts

Seven scripts find what v0.3 left in your cluster and change it for v0.4.0, such as Velero's storage location and the sign-in rule for administrators. Without `apply` they only tell you what there is to do, and you can run each one again at any time. See the [upgrade notes](https://oss.zeabur.com/docs/zeabur/upgrade/notes#run-the-upgrade-scripts).
