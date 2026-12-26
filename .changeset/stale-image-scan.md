---
default: patch
---

# A service with a new image no longer shows the scan of the old one

After a StatefulSet, DaemonSet or CronJob gets a new image, its **Security** page says that the image isn't scanned yet until Trivy Operator has scanned the new one. Before, it could show the old image's vulnerabilities, or say that nothing was found. **Cluster** → **Security** no longer counts the old image either.
