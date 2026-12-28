---
default: patch
---

# Editing a file keeps the line ends of the lines you didn't change

In a file with both Windows and Unix line ends, a save changed all of them to Windows line ends. Now the lines you didn't change keep theirs, and a new line gets a Unix line end.
