---
default: minor
---

# Change a service's start command in its settings

**Start command** in a service's **Settings** changes what its container runs: a shell command, which can be a script of several lines, or a program with its arguments. You can also change the arguments alone, and set a command for an image without a shell. **Use the image's own command** goes back. The review shows the command before and after, and says when a command that doesn't work would take the service down. New services from an image, a Git repository or a folder take one under **More settings**.

A scheduled task takes the same two types of command, and runs its image's own when you clear it. What you type in a shell command reaches the shell as it is, `$(date)` and `$$` included.

The bar of pending changes sets the name of each setting apart from its values, and on a phone lists the names only.

In the API, `command` and `args` of a new service are now one `startCommand`, and the command of a scheduled task is a shell command or a program with its arguments.
