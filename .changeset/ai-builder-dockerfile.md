---
default: patch
---

# Builds with AI use the Dockerfile you add or edit

With **Write a Dockerfile with AI**, a Dockerfile you add to or edit in the repository takes effect in the next build. After you change **Root directory**, AI writes a Dockerfile for the new folder if it has none. Before, both needed **Build again without the cache**. This needs Zeabur Builder 0.5.0.
