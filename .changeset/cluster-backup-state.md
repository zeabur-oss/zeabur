---
default: patch
---

# Cluster Backups shows the same state as each project

A storage location on Cluster Backups now follows its newest finished backup. A location that Velero can reach, but whose newest backup failed, says so instead of "Reachable". A new list at the top names every project with a failing or unreadable volume, database or namespace, with the same state the project's own Backups tab shows.

`GET /api/v1/cluster/backups` gives each location a `state` and each backup the `location` it wrote to. `GET /api/v1/cluster/backups/targets` is new.
