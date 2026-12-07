---
default: patch
---

# Each node on the cluster page is one row

The node list on the cluster page is a table: name, CPU, memory, disk, replicas and actions line up in columns. Memory shows once, as a bar split into system, Zeabur components, services and free, with the legend in the column header. Its percentage, its bar and its reserve mark now all count against the node's allocatable memory, so the bar fills as far as the percentage says.
