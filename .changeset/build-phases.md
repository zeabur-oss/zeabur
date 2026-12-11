---
default: patch
---

# The Builds tab shows each build in four phases

Each build in the Builds tab shows a thin progress bar over its four phases: get the source, analyze the project, build the image and push the image. The line under the bar says which phase runs or failed, how many are done and the total time. Under it, each phase has its own time, a short summary and its own output: the source and analysis output, and the build's steps with their output and errors, with cached steps folded into one line. The newest build opens its phases while it runs or when it failed. After the build's replica is deleted, the phases and their times stay without the output.
