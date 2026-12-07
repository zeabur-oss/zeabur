---
default: patch
---

# Cluster changes apply exactly the writes you reviewed

- Notifications, backups and restores, S3 destinations, the GitHub App and node maintenance now apply the writes their plan showed, as a project change does. These dialogs no longer count down to an expiry.
- Values you never saw still expire after ten minutes: the keys a backup copies from an S3 destination, a new backup key, and the private key and webhook secret of a new GitHub App. Only plans that carry such values count down.
- Before it writes, Zeabur OSS checks that each write is one that change makes. A write it does not make is refused with `400`.
- A sealed value opens only for the Secret, the keys and the person it was planned for.
- The `apply` endpoints of these changes take `request` and `writes` instead of `token`; the GitHub App apply takes `writes`. A plan answer has `writes` in the shape a project plan has, and `expiresAt` only when it carries sealed values.
