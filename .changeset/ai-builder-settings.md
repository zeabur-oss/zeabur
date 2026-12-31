---
default: minor
---

# Let AI write a Dockerfile in the projects you choose

For code without a Dockerfile, AI can read it and write one. Under **Cluster** → **Settings**, choose the provider and model, enter an API key and select the projects that can use it. You need Zeabur Builder 0.4 or later, and permission to change these settings for every project.

- **Write a Dockerfile with AI** is a build method in every project. A build that fails because Railpack can't tell how to build the code offers it too. Nothing is sent to the provider until you choose it.
- Zeabur OSS saves the key as a secret in each selected project. If saving stops partway, you see what was saved, and saving again finishes it.
- `zeaburctl ai-builder` shows, saves and removes the same settings. It reads the key from a file or standard input.
