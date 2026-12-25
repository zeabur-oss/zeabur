---
default: patch
---

# Component settings have fields

**Other settings and YAML** of a component now has a field for each setting its chart declares, such as how many copies of its controllers Longhorn runs or whether Traefik runs on every node. A value that the chart does not accept says so at its field. The YAML field below edits the same values.
