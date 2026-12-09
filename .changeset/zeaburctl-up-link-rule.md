---
default: patch
---

# Apply one link rule when packing a folder

`zeaburctl up` now skips a symbolic link that goes up (`..`) after a folder name, or that has an empty target, as Builder does.
