---
default: patch
---

# Member changes apply the writes their plan showed

- Inviting, changing access, removing a member and API token changes now apply the writes their plan showed. Their dialogs no longer count down to an expiry.
- An invitation's link is made when you plan it, and the page shows it only after apply. The plan's `Invitation` write holds only the link's hash.
- When a write is not one that change makes, apply answers `400` before it writes anything. When an object changed after the plan, apply answers `409`.
- `POST /api/v1/members/apply` takes `change` and `writes` instead of `token`. The plan answer has `writes` in the shape a project plan has, `link` for an invitation. A new or renewed API token's `TokenRequest` is the last write, and apply issues a token only for that write. The apply answer no longer has `link`.
