---
default: major
---

# Read Zeabur Catalog v2 and keep your component values in the HelmChartConfig

Zeabur reads the catalog from `https://oss-catalog.zeabur.com/v2/`. If you set `catalog.url` in the chart's values, change `/v1/` to `/v2/`.

The values you set for a component's chart go into `spec.values` of the HelmChartConfig with the chart's name, under the field manager `zeabur-settings`. The HelmChart holds the catalog's values. Zeabur no longer writes the `catalog.zeabur.com/inputs` annotation; the first plan after the upgrade moves the values in that annotation to the HelmChartConfig. A value that you set with `kubectl` in `spec.values` stays when Zeabur applies the component again. When you save a key in the form that you also set with `kubectl`, the form's value replaces it. When you remove a key in the form, only that key goes.

Installing a component that takes values needs helm-controller v0.16.27 or later (K3s or RKE2 1.33 or later). On an older cluster, the plan tells you to upgrade.

A template with a setup Job, such as Ghost or Mattermost, keeps its routes closed until the Job is complete. The project page shows the Job's state. When the Job is complete, select **Open** to plan and apply the routes. If the Job fails, the routes stay closed.

Zeabur compares the architectures of a template or component with the `kubernetes.io/arch` labels of the nodes. If no node matches, the plan is refused. If only some nodes match, the plan shows a warning.

`zeaburctl components export` no longer takes `--profile`. The catalog has one set of values for each component.
