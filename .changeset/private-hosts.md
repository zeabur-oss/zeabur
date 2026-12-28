---
default: minor
---

# Private registries are read only when an administrator allows them

When you enter an image, Zeabur OSS reads its port from the registry. It no longer connects to a registry on a private network unless an administrator lists the host in `privateHosts`. You can still deploy the image and enter the port yourself. The registry in `builds.registry` is always allowed.
