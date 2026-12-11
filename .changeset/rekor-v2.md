---
default: patch
---

# Release signatures go to Rekor v2

The signatures of Zeabur's release files, images and chart are now recorded in Sigstore's Rekor v2 log, with a timestamp from Sigstore's timestamp authority. To verify them, use cosign 3.0.5 or later. The verification commands do not change, and earlier releases still verify.
