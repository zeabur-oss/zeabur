# CRD corpus

The CustomResourceDefinitions of the third-party kinds Zeabur reads or writes through its own
types, one file per component of the [Zeabur Catalog](https://github.com/zeabur-oss/catalog).
Tests check each type against the `openAPIV3Schema` here, so a type follows the chart release
the catalogue installs.

- Source: `zeabur-oss/catalog` at commit `17002b3a99f72840f270a90b642dbf1b749a355a`,
  profile `single-node`, Kubernetes version `1.37.0`, rendered as `../charts` is (see its README).
- Only the CRDs that `crd_names` in `scripts/render-chart-corpus.sh` lists, verbatim. A product the
  catalogue does not install has its CRD from the release the module follows (`outside_crds`).

Regenerate with network access to the chart registries:

```sh
nix develop -c scripts/render-chart-corpus.sh
```

| Component | File | Releases (name@version) | CRDs | Licence |
| --- | --- | --- | --- | --- |
| cert-manager | `cert-manager.yaml` | cert-manager@v1.21.3, issuers@inline | `clusterissuers.cert-manager.io` | [Apache-2.0](https://github.com/cert-manager/cert-manager/blob/master/LICENSE) |
| cloudnative-pg | `cloudnative-pg.yaml` | cloudnative-pg@0.29.1, plugin-barman-cloud@0.9.0 | `backups.postgresql.cnpg.io`, `clusters.postgresql.cnpg.io`, `clusterimagecatalogs.postgresql.cnpg.io`, `scheduledbackups.postgresql.cnpg.io`, `objectstores.barmancloud.cnpg.io` | [Apache-2.0](https://github.com/cloudnative-pg/charts/blob/main/LICENSE) |
| dragonfly-operator | `dragonfly-operator.yaml` | dragonfly-operator@v1.7.1 | `dragonflies.dragonflydb.io` | [Apache-2.0](https://github.com/dragonflydb/dragonfly-operator/blob/main/LICENSE) |
| falco | `falco.yaml` | policy-report-crds@ed0ca5a1c7788055074c7500915b76fc4518ed33, alert-readers@inline, falco@9.2.1 | `policyreports.wgpolicyk8s.io`, `clusterpolicyreports.wgpolicyk8s.io` | [Apache-2.0](https://github.com/falcosecurity/charts/blob/master/LICENSE) |
| k8up | `k8up.yaml` | k8up@4.10.1 | `backups.k8up.io`, `podconfigs.k8up.io`, `restores.k8up.io`, `schedules.k8up.io`, `snapshots.k8up.io` | [Apache-2.0](https://github.com/k8up-io/k8up/blob/master/LICENSE) |
| longhorn | `longhorn.yaml` | longhorn@1.13.0, ui-policy@inline | `replicas.longhorn.io`, `volumes.longhorn.io` | longhorn: [Apache-2.0](https://github.com/longhorn/charts/blob/v1.13.x/LICENSE); ui-policy: [Apache-2.0](https://github.com/zeabur-oss/catalog/blob/main/LICENSE) (catalogue) |
| mariadb-operator | `mariadb-operator.yaml` | mariadb-operator-crds@26.10.2, mariadb-operator@26.10.2 | `backups.k8s.mariadb.com`, `mariadbs.k8s.mariadb.com`, `restores.k8s.mariadb.com` | [MIT](https://github.com/mariadb-operator/mariadb-operator/blob/main/LICENSE), notice in `LICENSE-mariadb-operator.txt` |
| moco | `moco.yaml` | moco@0.28.0 | `backuppolicies.moco.cybozu.com`, `mysqlclusters.moco.cybozu.com` | [Apache-2.0](https://github.com/cybozu-go/moco/blob/main/LICENSE) |
| mongodb-kubernetes | `mongodb-kubernetes.yaml` | mongodb-kubernetes@1.16.0 | `mongodbcommunity.mongodbcommunity.mongodb.com` | [Apache-2.0](https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/LICENSE-MCK) (to manage MongoDB Community clusters) |
| percona-mongodb | `percona-mongodb.yaml` | psmdb-operator@1.23.2 | `perconaservermongodbbackups.psmdb.percona.com`, `perconaservermongodbrestores.psmdb.percona.com`, `perconaservermongodbs.psmdb.percona.com` | [Apache-2.0](https://github.com/percona/percona-helm-charts/blob/main/LICENSE) |
| seaweedfs-operator | `seaweedfs-operator.yaml` | seaweedfs-operator@0.1.47 | `buckets.seaweed.seaweedfs.com`, `s3credentials.seaweed.seaweedfs.com`, `s3identities.seaweed.seaweedfs.com`, `s3policies.seaweed.seaweedfs.com`, `s3policybindings.seaweed.seaweedfs.com`, `seaweeds.seaweed.seaweedfs.com` | [Apache-2.0](https://github.com/seaweedfs/seaweedfs-operator/blob/master/LICENSE) |
| system-upgrade-controller | `system-upgrade-controller.yaml` | crds@v0.21.1, controller@v0.21.1 | `plans.upgrade.cattle.io` | [Apache-2.0](https://github.com/rancher/system-upgrade-controller/blob/master/LICENSE) |
| traefik | `traefik.yaml` | gateway-api-crds@v1.6.3, traefik@42.1.3 | `gatewayclasses.gateway.networking.k8s.io`, `gateways.gateway.networking.k8s.io`, `httproutes.gateway.networking.k8s.io` | gateway-api-crds: [Apache-2.0](https://github.com/kubernetes-sigs/gateway-api/blob/main/LICENSE); traefik: [Apache-2.0](https://github.com/traefik/traefik-helm-chart/blob/master/LICENSE) |
| velero | `velero.yaml` | velero@12.2.5 | `backups.velero.io`, `backupstoragelocations.velero.io`, `downloadrequests.velero.io`, `podvolumebackups.velero.io`, `restores.velero.io`, `schedules.velero.io` | [Apache-2.0](https://github.com/vmware-tanzu/helm-charts/blob/main/LICENSE) |
| vertical-pod-autoscaler | `vertical-pod-autoscaler.yaml` | vpa@0.17.0 | `verticalpodautoscalers.autoscaling.k8s.io` | [Apache-2.0](https://github.com/kubernetes/autoscaler/blob/master/LICENSE) |
| victoria-metrics-operator | `victoria-metrics-operator.yaml` | operator@0.68.1 | `vmalertmanagerconfigs.operator.victoriametrics.com`, `vmprobes.operator.victoriametrics.com` | [Apache-2.0](https://github.com/VictoriaMetrics/helm-charts/blob/master/LICENSE) |
| zeabur-builder | `zeabur-builder.yaml` | tls@inline, zot@0.1.134, builder@0.3.0 | `builds.builder.zeabur.com`, `buildruns.builder.zeabur.com`, `clusterbuilders.builder.zeabur.com` | tls: [Apache-2.0](https://github.com/zeabur-oss/catalog/blob/main/LICENSE) (catalogue); zot: [Apache-2.0](https://github.com/project-zot/helm-charts/blob/main/LICENSE); builder: [Apache-2.0](https://github.com/zeabur-oss/builder/blob/main/LICENSE) |
