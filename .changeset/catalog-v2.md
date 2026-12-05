---
default: major
---

# Read Zeabur Catalog v2 and keep your component values in the HelmChartConfig

Zeabur reads the catalog from `https://oss-catalog.zeabur.com/v2/`. If you set `catalog.url` in the chart's values, change `/v1/` to `/v2/`.

The values you set for a component's chart go into `spec.values` of the HelmChartConfig with the chart's name, under the field manager `zeabur-settings`. The HelmChart holds the catalog's values. Zeabur no longer writes the `catalog.zeabur.com/inputs` annotation; the first plan after the upgrade moves the values in that annotation to the HelmChartConfig. A value that you set with `kubectl` in `spec.values` stays when Zeabur applies the component again.

Installing a component that takes values needs helm-controller v0.16.27 or later (K3s or RKE2 1.33 or later). On an older cluster, the plan tells you to upgrade.

`zeaburctl components export` no longer takes `--profile`. The catalog has one set of values for each component.
