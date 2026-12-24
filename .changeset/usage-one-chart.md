---
default: minor
---

# Usage shows the current value, the maximum and the restarts in one chart

A service's **Usage** tab has one chart for CPU and one for memory. Each starts with the current value and its share of the maximum, and marks what is reserved, the maximum, restarts and out-of-memory stops. The charts share one time range, one switch between replicas and total, and the same hover. The tab warns when a replica uses 90% of its memory maximum.

Without a metrics store, the tab shows the current values as bars and offers to install one. No store, a store that can't be read and no samples in the range are three different messages.

The **Overview** of a database that an operator runs shows how full its disk is.
