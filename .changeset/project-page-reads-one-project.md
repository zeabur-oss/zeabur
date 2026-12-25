---
default: patch
---

# A project's pages no longer read every other project

Each page of a project read the whole project list to show one name and icon: about 11 requests to kube-apiserver for each project in the cluster. The list is now read when you open the project switcher.
