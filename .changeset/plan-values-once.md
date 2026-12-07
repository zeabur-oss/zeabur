---
default: patch
---

# The component dialog shows each release's values once

The **Values** section of the component dialog no longer repeats each chart release's values; the HelmChartConfig step shows them. **Values** lists only Secret keys, and the dialog leaves it out when the component has none.
