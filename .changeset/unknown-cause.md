---
default: minor
---

# A service that fails without a known cause shows what changed before

**Overview** says when no cause is found yet. If something changed in the hour before the service started to fail, it names that change, such as "Image updated, and errors began after that", and **Roll back** undoes a deployment. **See the diagnosis** lists the changes before the failure, those of config files and secrets included, and what was checked: the logs, the settings the app reads, its memory and its server. **Copy diagnosis** includes both. The API gives the same answer at `/api/v1/projects/{project}/services/{kind}/{name}/failure`.
