---
default: minor
---

# Upgrade a deployed template

Open **Add** → **App template** and choose a template already in the project to upgrade it. Template objects are now written with the field manager `zeabur-catalog`, so an upgrade keeps the fields someone changed after the deploy and lists them. For each field you keep the current value or take the template's. To deploy a template with kubectl, apply the export with `--field-manager zeabur-catalog`.
