---
default: major
---

# Give GitHub access to a project by its UID

After the upgrade, update Zeabur Builder first. Then open **Cluster** → **Settings** → **Deploy from GitHub** and, for each account that asks for it, select **Choose projects**, check the list, and select **Review changes** and **Apply**. Until then, builds from private repositories of that account stop. An account that every project can use needs no step.

Access to GitHub repositories is given to a project itself, by its UID. A project that you delete and create again needs a new grant. The list marks projects that were deleted or created again, and a deleted project no longer makes a later change fail.

In the API, `grants` replaces `namespaces` in the installations of `/api/v1/cluster/github-app`.
