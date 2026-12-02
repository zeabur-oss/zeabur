# CRD corpus

The CustomResourceDefinitions of the third-party kinds Zeabur reads or writes through its own
types, one file per component of the [Zeabur Catalog](https://github.com/zeabur-oss/catalog).
Tests check each type against the `openAPIV3Schema` here, so a type follows the chart release
the catalogue installs.

- Source: `zeabur-oss/catalog` at commit `17002b3a99f72840f270a90b642dbf1b749a355a`,
  profile `single-node`, Kubernetes version `1.37.0`, rendered as `../charts` is (see its README).
- Only the CRDs that `crd_names` in `scripts/render-chart-corpus.sh` lists, verbatim.

Regenerate with network access to the chart registries:

```sh
nix develop -c scripts/render-chart-corpus.sh
```

| Component | File | Releases (name@version) | CRDs | Licence |
| --- | --- | --- | --- | --- |
| k8up | `k8up.yaml` | k8up@4.10.1 | `backups.k8up.io`, `restores.k8up.io`, `schedules.k8up.io`, `snapshots.k8up.io` | [Apache-2.0](https://github.com/k8up-io/k8up/blob/master/LICENSE) |
| velero | `velero.yaml` | velero@12.2.5 | `backups.velero.io`, `backupstoragelocations.velero.io`, `downloadrequests.velero.io`, `podvolumebackups.velero.io`, `restores.velero.io`, `schedules.velero.io` | [Apache-2.0](https://github.com/vmware-tanzu/helm-charts/blob/main/LICENSE) |
