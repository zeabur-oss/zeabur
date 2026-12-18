---
default: patch
---

# `zeaburctl up --output json` names the build it started

After the upload, `zeaburctl up` waits up to 60 seconds for Zeabur Builder to start the BuildRun of the uploaded folder, and names it. With `--output json` it prints one JSON object on stdout: the project, the service, the folder's digest and the BuildRun, so the next command can follow the build without reading the progress text.
