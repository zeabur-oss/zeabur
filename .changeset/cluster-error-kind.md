---
default: patch
---

# Error messages say whether the cluster or Zeabur failed

When a part of the cluster fails a request, such as an admission webhook with no running pod, the error now says the cluster could not complete the request and asks you to read the details. It no longer says something went wrong in Zeabur. The API returns these errors with the new problem kind `cluster-error` and status `500`.

When Zeabur stops a project deletion because a database backup does not read as its definition, the error now says the request conflicts with how things are now. It no longer says the cluster rejected the change.
