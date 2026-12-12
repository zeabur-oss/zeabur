---
default: minor
---

# Edit a template before deployment

Choose **Settings** next to a service to adjust its storage, compute or scheduling before deployment. Expand **All objects** to edit YAML. The form keeps your edits when you change other inputs and flags conflicts before review. You can also inspect the edits as JSON Patch and export a Kustomize project for local review.

New deployments can save settings and YAML edits in the project. Upgrades reapply those edits. Review a previous version to restore its settings as a new deployment without rolling back volume data or generated passwords.
