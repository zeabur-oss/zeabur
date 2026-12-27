---
default: patch
---

# Importing services, changing ports, adding domains and growing disks

- When you import a Compose file, Zeabur lists each temporary folder it leaves out and tells you where the service will write those files.
- When a port change could also affect a replica running on its own, Zeabur stops and names that replica.
- To add a wildcard domain such as `*.apps.example.com` with your own certificate, the certificate must list that wildcard. A certificate for a single address could previously pass the check.
- A service could show the wrong disk usage and grow a second disk with a similar name. Zeabur now measures and grows only the disks mounted at the path you choose.
