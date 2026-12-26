---
default: patch
---

# An HTTPRoute with two weights isn't taken for maintenance

A domain on an HTTPRoute shows maintenance only when it sends to the maintenance port of the project's page server. Before, a route with one backend of weight 1 and others of weight 0 looked the same. If you deleted the page server during maintenance, deploy the **Error pages** template again to turn maintenance off.
