---
default: patch
---

# Recovery views show the state and the action, and the commands are in the docs

A project being deleted has a page of its own: how the deletion is going, what still cleans up and, when it is slow, **Force delete** with what it can leave behind. It no longer shows suggestions, **Add** or settings that can't apply. An empty project shows only the ways to add a service. Messages about nodes, certificates, permissions and leftover database objects name the next step in Zeabur OSS or who can help. The matching `kubectl` steps are in the docs.

The template form no longer downloads a Kustomize project. It links to the docs, where `zeaburctl templates export` prints the template's YAML.
