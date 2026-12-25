---
default: patch
---

# Working with files no longer hangs when a command writes many errors

Searching, downloading or deleting files could wait without end, or show only a part of the results, when the command in the container wrote many error lines, such as one **Permission denied** for each folder. It now finishes and shows the error or everything it found.

Zeabur Proxy closes a connection that doesn't finish its TLS handshake in 10 seconds, and no longer keeps a CPU busy when it has too many files open.
