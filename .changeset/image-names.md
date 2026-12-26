---
default: patch
---

# Image names are read as the registry reads them

- Checking an image uses the credential whose repository path fits best.
- `docker.io/nginx` and `docker.io/library/nginx` are one repository on the Builds tab. A name on `registry-1.docker.io` stays as you wrote it.
- The form refuses names that no registry accepts, such as `acme/web..api`.
