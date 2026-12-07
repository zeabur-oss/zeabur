---
default: patch
---

# Bucket status from the server

An object storage bucket in the API sends `health` for its status dot, so the page no longer works it out from the phase. A phase the operator does not write today shows as idle, with the phase as written next to it.
