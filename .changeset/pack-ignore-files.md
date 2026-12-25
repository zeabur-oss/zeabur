---
default: patch
---

# An upload stops when a file in the folder can't be read

When a `.gitignore` or `.dockerignore` can't be read, or isn't UTF-8 text, the upload stops and names the file. This holds for `zeaburctl up` and for **Upload a folder**. Any other file or folder that can't be read stops the upload the same way. `zeaburctl up` also names a file whose name isn't UTF-8, unless an ignore file leaves it out.
