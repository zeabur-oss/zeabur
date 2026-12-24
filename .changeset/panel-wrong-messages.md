---
default: patch
---

# Fix pages that said the wrong thing or led nowhere

- Before you isolate a project, the review says that other projects can no longer reach its services, and the button reads **Isolate** instead of **Allow**.
- An address of a project or a service that doesn't exist says so and links back. It no longer looks like an empty project. `GET /api/v1/projects/{project}` answers 404 for a project without a namespace.
- A database or object storage page shows its state once, next to the name.
- The domains of a project no longer carry a green mark that was about the service, not the domain.
- A database without a place for backups no longer says "No backups yet" above a list of backups.
- A StatefulSet that keeps data on no volume gets instructions to export the data and create the service again, instead of a **Fix** that Kubernetes refuses.
- When the browser refuses to copy, the text opens selected, so you can copy it yourself.
