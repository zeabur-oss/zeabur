---
default: minor
---

# Each deployment is named by what it changed

**Deployments** names each version by its change, such as "Image updated" or "2 variables changed", with the revision number and the image below. When the cluster no longer keeps the version before it, the row says that the change was not recorded. **Compare** lists the settings that differ from the running version, and the YAML diff is one click further. Recent warnings are listed under the deployments with the cluster's own message.
