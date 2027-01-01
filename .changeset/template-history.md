---
default: major
---

# Templates keep YAML edits without a deployment history

**BREAKING:** after you upgrade Zeabur OSS, run `0008-template-edits.sh` before you upgrade a template deployed with **Save deployment history**. It keeps the YAML edits made when the template was deployed, then deletes the saved history. Until you run it, upgrading such a template stops and names the script. [The upgrade notes](https://oss.zeabur.com/docs/zeabur/upgrade/notes#template-deployment-history) show how.

The switch and **Restore settings from v1** are gone. YAML edits made when deploying a template now count like any later change: an upgrade keeps your value and shows the template's next to it. An upgrade no longer stops because an old edit doesn't fit the new template.

Editing one variable in the YAML used to keep every variable of that container as it was, so an upgrade with a new domain left the old one in the app. Now only the variables you edited stay.
