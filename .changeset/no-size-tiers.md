---
default: patch
---

# New services and databases start from values with a source, not a size

The Small, Medium and Large sizes are gone. A service made from an image or Git starts with 20m CPU, 128 MiB of memory and a 256 MiB memory maximum; change them in **Settings** → **Compute**, where the Vertical Pod Autoscaler's suggestions show once it has measured the service. A new database or object storage starts from the CPU, memory and disk of its Zeabur Catalog template, and its settings take CPU and memory amounts instead of a size. The plan API ignores the `size` field of image and Git services, and `GET /api/v1/service-sizes` is gone.
