---
default: minor
---

# Choose which projects can build with AI

With Zeabur Builder 0.4, choose the model that writes a Dockerfile for projects without one, and which projects can use it. `zeaburctl ai-builder` shows, saves and removes these settings. Give the API key in a file or through standard input. Each new key goes in a separate secret in each selected project. Projects you can't open are skipped. The new key is used only after every selected project has it. If a project still has an unused key, the result names it; save again without a key to delete it.
