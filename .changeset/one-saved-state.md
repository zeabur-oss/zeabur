---
default: patch
---

# Saved browser choices are read one way

The web now reads every choice it saves in the browser (locale, dock height, project view, recent items, pinned kinds, sidebar and list state, last known cluster) through one checked reader. A saved value that no longer parses gives the default again. Choices saved by an earlier version are read once more as defaults.
