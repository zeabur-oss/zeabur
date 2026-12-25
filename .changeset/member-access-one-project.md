---
default: patch
---

# Changing a member's access no longer takes away more than you asked

When Kubernetes refuses a member's new role, they keep the old one. Before, they could end up with no access to the project. **Add member** in a project now changes only that project, so a change that another admin made to the member's other projects stays. The same goes for a new role of an API token that Kubernetes refuses.

The role bindings in projects now have the role in their name, such as `zeabur-member-ada:developer`. A binding with an earlier name keeps working, and Zeabur OSS replaces it at the next change of that role.
