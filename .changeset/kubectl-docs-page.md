---
default: patch
---

# A docs page for working in Zeabur OSS with kubectl

"Use Zeabur OSS with kubectl" lists the Kubernetes objects behind projects, services, domains and builds, and shows how to check who you are and what you may do, wait for a deploy from Git, read why a build failed, and read events and logs. "Let an agent install for you" adds a prompt that hands an installed Zeabur OSS to a coding agent, which signs in as you with a device code.

With `--output json`, a zeaburctl error now names in `next` the docs page to read, such as `https://oss.zeabur.com/docs/zeabur/deploy/upload.md`. `zeaburctl --help` points to `https://oss.zeabur.com/llms.txt`.
