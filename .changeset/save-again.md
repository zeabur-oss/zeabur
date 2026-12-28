---
default: patch
---

# Save a mounted file twice in a row

If you kept typing while a file from a ConfigMap or Secret was being saved, saving again right away could fail with **A newer version was saved while you were editing**. **Review changes** now waits until the page has read the version you just saved.
