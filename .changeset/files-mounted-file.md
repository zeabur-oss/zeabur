---
default: patch
---

# A file mounted on its own opens in the Files tab

A ConfigMap key mounted as one file with `subPath`, such as `/etc/nginx/nginx.conf`, now opens as that file on the Files tab, with its text and the button that edits the ConfigMap. Before, it showed a "not a folder" error. The container says which mount points are files.
