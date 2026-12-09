---
default: patch
---

# The account menu shows your display name

The account menu shows the display name from Zeabur Identity. Without one, it shows your user name without `zeabur:`. Other user names show in full: the browser no longer cuts them at the last `:`.

The display name reaches Zeabur once your cluster's authentication configuration maps it, which needs a Zeabur Identity release with zeabur-oss/identity#304.
