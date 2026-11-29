---
default: patch
---

# Service Settings warns when usage is above the request or memory ran out

When the busiest replica of a container uses more than the reserved CPU or memory, the CPU and memory fields in a service's Settings now say that it may get less when the node is busy. The warning follows the fields as you type, and nothing shows without usage data. When a container last stopped because it went over its memory maximum (`OOMKilled`), the memory fields say when, and suggest raising the maximum.
