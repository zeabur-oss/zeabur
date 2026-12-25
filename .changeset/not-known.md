---
default: patch
---

# Pages say when something couldn't be read

When Zeabur OSS couldn't read part of a project, some pages looked as if there was nothing there. They now say so.

- Requests no longer show 0 when the project's Services couldn't be read.
- **Home** says that a project's domains couldn't be read, and a server's list of services says that some projects are missing.
- When you create a project and the cluster's namespaces couldn't be read, the review warns that the project gets no network isolation. You can still create it.
- **Where it runs** names the server that has a service's data, also when you can't list the pods of every project or the service is stopped. If the disks couldn't be read, it says so.
- The text you copy for help with a service names what couldn't be read, instead of saying that there is no change, event or domain.
