---
default: patch
---

# Reviews say what a change does in plain words

The review of an image change names the image it replaces and the new one, such as `nginx` to `kk`, or the two tags when only the tag changes. A Pod Security warning from Kubernetes is now one sentence that says whether it was there before the change and whether it stops new replicas from starting. Kubernetes's own words are one click below it, and any other warning keeps them in view.

Reviews also stop repeating themselves. The general rule about restarts, the YAML paths of values the review already names and the second copy of each warning are gone. A service with one ready replica of two is no longer called a service with one replica, and a service that stops all its replicas first no longer says that it stays up.
