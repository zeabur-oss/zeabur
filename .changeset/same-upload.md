---
default: patch
---

# The web interface, `zeaburctl` and `kubectl` agree on the same files

A folder uploads the same files from the web interface and from `zeaburctl up`. Both now read `.gitignore` as Git does and `.dockerignore` as Docker does, so an exception such as `!docs/README.md` works inside an excluded folder. A `Dockerfile` listed in `.dockerignore` is still uploaded, as with `docker build`, so the project builds with it. Empty folders are no longer uploaded.

YAML in the web interface means what it means to `kubectl`. `0755` is octal, and the editor marks a value such as `yes` that needs quotation marks. A field that doesn't exist is named when you create an object, as it already was when you edit one.
