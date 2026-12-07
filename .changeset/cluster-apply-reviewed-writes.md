---
default: patch
---

# Cluster changes apply the writes their plan showed

- Notifications, backups and restores, S3 destinations, the GitHub App and node maintenance now apply the writes their plan showed, as a project change does. These dialogs no longer count down to an expiry.
- Only plans with sealed values count down. These values expire after ten minutes: the keys a backup copies from an S3 destination, a new backup key, and the private key and webhook secret of a new GitHub App.
- When a write is not one that change makes, apply answers `400` before it writes anything.
- The apply endpoints of these changes take `request` and `writes` instead of `token`; the GitHub App apply takes only `writes`. A plan answer has `writes` in the shape a project plan has, and `expiresAt` only when it carries sealed values.
