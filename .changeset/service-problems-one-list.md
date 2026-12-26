---
default: patch
---

# Each problem of a service is listed once

**Overview** lists each problem of a service once, and **See the diagnosis** has its cause and what to do. A failed build, an app that listens on another port and a domain without a DNS record now read the same way as every other problem, and also show on **Home** and the project page when they stop the service. An address that only waits for the service to start is no longer listed as a problem of its own.

In the API, `diagnoses` covers failed builds, wrong ports and domains, and each entry has a `severity`. `refusedPort` and `consequence` are gone; `portFix` holds the port to change to.
