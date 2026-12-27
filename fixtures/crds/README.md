# CRD corpus

The CustomResourceDefinitions of the third-party kinds Zeabur reads or writes through its own
types, one file per component of the [Zeabur Catalog](https://github.com/zeabur-oss/catalog).
Tests check each type against the `openAPIV3Schema` here, so a type follows the chart release
the catalogue installs.

- Source: `zeabur-oss/catalog` at commit `a7056234db21d12b9ae2ee42931d62db2caafd71`,
  Kubernetes version `1.37.0`, rendered as `../charts` is (see its README).
- Only the CRDs that `crd_names` in `scripts/render-chart-corpus.sh` lists, verbatim. A product the
  catalogue does not install has its CRD from the release the module follows (`outside_crds`).

Regenerate with network access to the chart registries:

```sh
nix develop -c scripts/render-chart-corpus.sh
```

| Component | File | Releases (name@version) | CRDs | Licence |
| --- | --- | --- | --- | --- |
| cert-manager | `cert-manager.yaml` | cert-manager@v1.22.0, issuers@inline | `clusterissuers.cert-manager.io` | [Apache-2.0](https://github.com/cert-manager/cert-manager/blob/master/LICENSE) |
| cloudnative-pg | `cloudnative-pg.yaml` | cloudnative-pg@0.30.0, plugin-barman-cloud@0.9.0, image-catalog@inline | `backups.postgresql.cnpg.io`, `clusters.postgresql.cnpg.io`, `clusterimagecatalogs.postgresql.cnpg.io`, `scheduledbackups.postgresql.cnpg.io`, `objectstores.barmancloud.cnpg.io` | [Apache-2.0](https://github.com/cloudnative-pg/charts/blob/main/LICENSE) |
| dragonfly-operator | `dragonfly-operator.yaml` | dragonfly-operator@v1.9.0 | `dragonflies.dragonflydb.io` | [Apache-2.0](https://github.com/dragonflydb/dragonfly-operator/blob/main/LICENSE) |
| falco | `falco.yaml` | policy-report-crds@ed0ca5a1c7788055074c7500915b76fc4518ed33, alert-readers@inline, falco@9.2.2 | `policyreports.wgpolicyk8s.io`, `clusterpolicyreports.wgpolicyk8s.io` | [Apache-2.0](https://github.com/falcosecurity/charts/blob/master/LICENSE) |
| k8up | `k8up.yaml` | k8up-crds@4.10.1, k8up@4.10.1 | `backups.k8up.io`, `podconfigs.k8up.io`, `restores.k8up.io`, `schedules.k8up.io`, `snapshots.k8up.io` | [Apache-2.0](https://github.com/k8up-io/k8up/blob/master/LICENSE) |
| keda | `keda.yaml` | keda@2.21.1 | `scaledobjects.keda.sh` | [Apache-2.0](https://github.com/kedacore/charts/blob/main/LICENSE) |
| longhorn | `longhorn.yaml` | longhorn@1.13.1, local-class@inline, ui-policy@inline | `replicas.longhorn.io`, `volumes.longhorn.io` | longhorn: [Apache-2.0](https://github.com/longhorn/charts/blob/v1.13.x/LICENSE); ui-policy: [Apache-2.0](https://github.com/zeabur-oss/catalog/blob/main/LICENSE) (catalogue) |
| mariadb-operator | `mariadb-operator.yaml` | mariadb-operator-crds@26.10.2, mariadb-operator@26.10.2 | `backups.k8s.mariadb.com`, `mariadbs.k8s.mariadb.com`, `restores.k8s.mariadb.com`, `sqljobs.k8s.mariadb.com` | [MIT](https://github.com/mariadb-operator/mariadb-operator/blob/main/LICENSE), notice in `LICENSE-mariadb-operator.txt` |
| moco | `moco.yaml` | moco@0.29.0 | `backuppolicies.moco.cybozu.com`, `mysqlclusters.moco.cybozu.com` | [Apache-2.0](https://github.com/cybozu-go/moco/blob/main/LICENSE) |
| percona-mongodb | `percona-mongodb.yaml` | psmdb-operator-crds@1.24.0, psmdb-operator@1.24.0 | `perconaservermongodbbackups.psmdb.percona.com`, `perconaservermongodbrestores.psmdb.percona.com`, `perconaservermongodbs.psmdb.percona.com` | [Apache-2.0](https://github.com/percona/percona-helm-charts/blob/main/LICENSE) |
| seaweedfs-operator | `seaweedfs-operator.yaml` | seaweedfs-operator@0.2.2 | `buckets.seaweed.seaweedfs.com`, `s3credentials.seaweed.seaweedfs.com`, `s3identities.seaweed.seaweedfs.com`, `s3policies.seaweed.seaweedfs.com`, `s3policybindings.seaweed.seaweedfs.com`, `seaweeds.seaweed.seaweedfs.com` | [Apache-2.0](https://github.com/seaweedfs/seaweedfs-operator/blob/master/LICENSE) |
| system-upgrade-controller | `system-upgrade-controller.yaml` | crds@v0.21.1, controller@v0.21.1 | `plans.upgrade.cattle.io` | [Apache-2.0](https://github.com/rancher/system-upgrade-controller/blob/master/LICENSE) |
| traefik | `traefik.yaml` | gateway-api-crds@v1.7.0, traefik-crds@43.3.0, traefik@43.3.0 | `gatewayclasses.gateway.networking.k8s.io`, `gateways.gateway.networking.k8s.io`, `httproutes.gateway.networking.k8s.io` | gateway-api-crds: [Apache-2.0](https://github.com/kubernetes-sigs/gateway-api/blob/main/LICENSE); traefik: [Apache-2.0](https://github.com/traefik/traefik-helm-chart/blob/master/LICENSE) |
| trivy-operator | `trivy-operator.yaml` | trivy-operator-crds@0.37.0, trivy-operator@0.39.0 | `exposedsecretreports.aquasecurity.github.io`, `vulnerabilityreports.aquasecurity.github.io` | [Apache-2.0](https://github.com/aquasecurity/trivy-operator/blob/main/LICENSE), NOTICE in `LICENSE-trivy-operator-NOTICE.txt` |
| velero | `velero.yaml` | velero@12.2.6 | `backups.velero.io`, `backupstoragelocations.velero.io`, `downloadrequests.velero.io`, `podvolumebackups.velero.io`, `restores.velero.io`, `schedules.velero.io` | [Apache-2.0](https://github.com/vmware-tanzu/helm-charts/blob/main/LICENSE) |
| vertical-pod-autoscaler | `vertical-pod-autoscaler.yaml` | vpa@0.18.0 | `verticalpodautoscalers.autoscaling.k8s.io` | [Apache-2.0](https://github.com/kubernetes/autoscaler/blob/master/LICENSE) |
| victoria-metrics-operator | `victoria-metrics-operator.yaml` | operator@0.69.0 | `vmalertmanagerconfigs.operator.victoriametrics.com`, `vmprobes.operator.victoriametrics.com` | [Apache-2.0](https://github.com/VictoriaMetrics/helm-charts/blob/master/LICENSE) |
| zeabur-builder | `zeabur-builder.yaml` | network-policies@inline, tls@inline, zot@0.2.2, builder@0.3.9 | `builds.builder.zeabur.com`, `buildruns.builder.zeabur.com`, `clusterbuilders.builder.zeabur.com` | tls: [Apache-2.0](https://github.com/zeabur-oss/catalog/blob/main/LICENSE) (catalogue); zot: [Apache-2.0](https://github.com/project-zot/helm-charts/blob/main/LICENSE); builder: [Apache-2.0](https://github.com/zeabur-oss/builder/blob/main/LICENSE) |
| mongodb-kubernetes | `mongodb-kubernetes.yaml` | mongodb-kubernetes@1.16.0 | `mongodbcommunity.mongodbcommunity.mongodb.com` | [Apache-2.0](https://github.com/mongodb/mongodb-kubernetes/blob/1.16.0/LICENSE-MCK) (to manage MongoDB Community clusters) |
