---
default: minor
---

# Choose which projects can build with AI

With Zeabur Builder 0.4, use `zeaburctl ai-builder` to review, save or remove the settings. Give the API key in a file or through standard input. The builder switches only when every selected project has the new key. If a project still has an unused key or stays on, the result names it. Save again without a key to finish cleanup. Removing the builder keeps project keys until Zeabur confirms it's gone.
