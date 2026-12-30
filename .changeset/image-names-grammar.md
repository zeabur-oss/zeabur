---
default: patch
---

# Image names are read as Docker and containerd read them

- A registry whose name has an upper-case letter and no dot, and a SHA-384 or SHA-512 digest, are no longer refused.
- Adding a service or changing its image now refuses a name that no container runtime takes, such as `acme/web..api`, before anything is applied.
- A Docker Hub image written as `docker.io/valkey/valkey` or `index.docker.io/library/postgres` is recognised like its short name, and a MariaDB written as `docker.io/library/mariadb` is offered a newer patch release as `mariadb` is.
