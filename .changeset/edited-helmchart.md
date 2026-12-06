---
default: patch
---

# A HelmChart edited with kubectl shows the HelmChartConfig to write

When someone changes the values of a component's `HelmChart` with `kubectl`, Zeabur's next write of it fails. The plan now marks that step as failed and shows two commands: one keeps the change in `spec.values` of the `HelmChartConfig` with the chart's name, and one gives the `HelmChart` back to Zeabur. The card of a component Zeabur installed, `zeaburctl components --help` and the docs say where to change a component's values.
