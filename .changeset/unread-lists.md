---
default: patch
---

# Pages say what they couldn't read instead of showing nothing

When you may not list something, or it fails to load, these places now say so:

- a project whose databases can't be read, on its page and in the sidebar
- **Activity**, when neither the timeline nor the recent events load
- **Files** and the terminal, when the replicas can't be listed
- the scheduled tasks in a service's settings
