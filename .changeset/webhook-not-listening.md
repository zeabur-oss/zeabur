---
default: patch
---

# Installing a component waits until its webhook answers

Some components check each new object with a webhook. Right after the install, that webhook can be unable to take a connection or have no trusted certificate for a few seconds. Zeabur OSS now waits up to 45 seconds for it, and then shows the cluster's answer. Before, it stopped with an error unless the webhook had no running pod.
