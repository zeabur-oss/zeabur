---
default: major
---

# Reading images from a registry on a private network needs an administrator's permission

When you enter an image, Zeabur OSS reads its port from the registry. It no longer connects to a registry with a private address, unless an administrator lists the host in `privateHosts`. The registry in `builds.registry` is always allowed. You can still deploy any image: enter the port yourself.

If your team uses a registry on a private network, add its host when you upgrade, such as `--set 'privateHosts={registry.internal:5000}'`. Zeabur Desktop and `zeaburctl ui` connect from your computer and don't need `privateHosts`.
