---
default: patch
---

# Strict means that the service meets the restricted level

A service that adds a capability such as `CHOWN` was shown as **Strict**, although the `restricted` level of the Pod Security Standards doesn't allow it. **Permissions at run time** now checks every rule of the level, so a service that was shown as **Strict** or **Compatible** can show **Set in YAML**. If its YAML has a setting that Strict doesn't allow, the row names it.

Setting a service to **Strict** removes the added capabilities except `NET_BIND_SERVICE`, and the review lists them. If the YAML has another setting that the chosen level doesn't allow, such as `runAsUser: 0`, the change is refused and the message names the setting. Before, such a service was set to Strict and never started.
