---
default: minor
---

# The cluster's events have one row for each cause

**Cluster > Events** now says in words what happened and to which service or server, with the original message below. Events of one service with the same cause share a row, so an image that can't be pulled no longer takes two or three. Click a row to open the service, the server or the object.

The filters are warnings or all events, the project, and a search that also finds reasons such as `BackOff` and kinds such as `Node`. They replace the menus for the kind and the reason.
