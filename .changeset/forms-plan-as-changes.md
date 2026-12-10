---
default: patch
---

# Forms are planned as changes

The forms that isolate a project, let another project in, add a private address, change build options, set up, stop or run volume backups and restore a volume now send their input to `plan` as one change each, and the server works out what to write. The ten endpoints that turned these forms into changes are removed from the API: `network-policy/isolate`, `network-policy/allow`, `network-policy/disallow`, `services/{kind}/{name}/private-address`, `builds/{build}/options`, `image-service/yaml`, `volumes/{claim}/backups/plan`, `volumes/{claim}/backups/now/plan`, `volumes/{claim}/backups/stop/plan` and `volumes/{claim}/restores/plan`. A script that called one of them sends the matching change to `plan` instead.
