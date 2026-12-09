---
default: patch
---

# Diff colours follow a sideways scroll

In a YAML diff, the red and green background of a changed line stopped at the edge of the box when the diff was scrolled sideways, which on a phone cut most lines. The background now spans the whole line. Highlighted lines in a YAML block are fixed the same way.
