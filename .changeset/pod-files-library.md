---
default: patch
---

# The container file browser's mount rules live in the Kubernetes library

What a container's mounts show and refuse (Secret volumes, the kernel's paths, read-only mounts, mount points) and the file listing and preview now sit in `zeabur-kube`, beside the commands that read the files. The routes keep reading the request, the access check, and writing the response. Nothing changes for people using the file browser.
