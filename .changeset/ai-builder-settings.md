---
default: minor
---

# Choose which projects can build with AI

With Zeabur Builder 0.4, choose the model that writes a Dockerfile for projects without one, and which projects can use it. Set it up under **Cluster** → **Settings**, or from a service: **Write a Dockerfile with AI** is now a build method in every project, and a build that Railpack can't plan offers it. Nothing is sent to the provider until you choose it. `zeaburctl ai-builder` shows, saves and removes these settings. Give the API key in a file or through standard input. Zeabur OSS saves the key as a secret in each selected project. You need permission to change AI builder settings for every project. The new key is used only after every selected project has it. If a key can't be deleted, the command lists the project and key name and exits with code `2`.
