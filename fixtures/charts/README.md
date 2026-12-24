# Chart corpus

Rendered Kubernetes manifests of real Helm charts, used to measure how much of real-world
input the projection covers. One file per component of the
[Zeabur Catalog](https://github.com/zeabur-oss/catalog), named
`<component>.yaml`, each holding every release of the component in install
order as one multi-document YAML stream.

- Source: `zeabur-oss/catalog` at commit `c87eec5fc2ac3030d947e28d2351d98d7042c3f5`.
- Kubernetes version `1.37.0` (the newest in its
  `config/kubernetes.yaml`).
- Rendered by the catalogue's own `zeabur-catalog render`: `helm template --include-crds`
  with the release's values, the components' CI test inputs (`testValue`/`default`) and
  values contributed by other components (CrowdSec's Traefik middleware). `urls` releases are
  the downloaded upstream manifests; `manifests` releases are the inline objects.
- CustomResourceDefinition documents and empty documents are removed. Everything else is
  verbatim, including Helm's `# Source:` comments.
- Deterministic: the catalogue is rendered twice and the script fails if the renders differ.
  The catalogue forbids generated secrets and certificates in charts (`zeabur-catalog render` checks
  it too), so no value had to be replaced.

Each file keeps the licence of the chart or manifests it was rendered from, named in the table
with the licence file of their repository. The MIT notices of CrowdSec's charts and the MariaDB
operator are in `LICENSE-crowdsec-helm-charts.txt` and `LICENSE-mariadb-operator.txt`,
Trivy Operator's NOTICE (Apache-2.0, section 4(d)) in `LICENSE-trivy-operator-NOTICE.txt`;
the Apache-2.0 text is in the `LICENSE` at the root.

Regenerate with network access to the chart registries:

```sh
nix develop -c scripts/render-chart-corpus.sh
```

| Component | File | Releases (name@version) | Licence | Documents | Bytes |
| --- | --- | --- | --- | --- | --- |
| blackbox-exporter | `blackbox-exporter.yaml` | blackbox-exporter@12.2.0 | [Apache-2.0](https://github.com/prometheus-community/helm-charts/blob/main/LICENSE) | 4 | 4571 |
| cert-manager | `cert-manager.yaml` | cert-manager@v1.22.0, issuers@inline | [Apache-2.0](https://github.com/cert-manager/cert-manager/blob/master/LICENSE) | 47 | 47340 |
| cloudnative-pg | `cloudnative-pg.yaml` | cloudnative-pg@0.30.0, plugin-barman-cloud@0.9.0, image-catalog@inline | [Apache-2.0](https://github.com/cloudnative-pg/charts/blob/main/LICENSE) | 23 | 46773 |
| crowdsec | `crowdsec.yaml` | ca@inline, crowdsec@0.24.3, bouncer-middleware@inline | crowdsec: [MIT](https://github.com/crowdsecurity/helm-charts/blob/main/LICENSE), notice in `LICENSE-crowdsec-helm-charts.txt`; bouncer-middleware: [Apache-2.0](https://github.com/zeabur-oss/catalog/blob/main/LICENSE) (catalogue) | 19 | 31111 |
| dragonfly-operator | `dragonfly-operator.yaml` | dragonfly-operator@v1.9.0 | [Apache-2.0](https://github.com/dragonflydb/dragonfly-operator/blob/main/LICENSE) | 14 | 15458 |
| external-secrets | `external-secrets.yaml` | external-secrets@3.0.0 | [Apache-2.0](https://github.com/external-secrets/external-secrets/blob/main/LICENSE) | 17 | 20473 |
| falco | `falco.yaml` | policy-report-crds@ed0ca5a1c7788055074c7500915b76fc4518ed33, alert-readers@inline, falco@9.2.2 | [Apache-2.0](https://github.com/falcosecurity/charts/blob/master/LICENSE) | 14 | 32140 |
| k8up | `k8up.yaml` | k8up-crds@4.10.1, k8up@4.10.1 | [Apache-2.0](https://github.com/k8up-io/k8up/blob/master/LICENSE) | 12 | 10588 |
| keda-http-add-on | `keda-http-add-on.yaml` | http-add-on@0.16.0 | [Apache-2.0](https://github.com/kedacore/charts/blob/main/LICENSE) | 21 | 23327 |
| keda | `keda.yaml` | keda@2.21.1 | [Apache-2.0](https://github.com/kedacore/charts/blob/main/LICENSE) | 23 | 30550 |
| keel | `keel.yaml` | keel@v1.2.3, webhook-policy@inline | [MPL-2.0](https://github.com/keel-hq/keel/blob/master/LICENSE) | 7 | 4440 |
| local-path-provisioner | `local-path-provisioner.yaml` | local-path-provisioner@0.0.39 | [Apache-2.0](https://github.com/rancher/local-path-provisioner/blob/master/LICENSE) | 8 | 8697 |
| longhorn | `longhorn.yaml` | longhorn@1.13.1, local-class@inline, ui-policy@inline | longhorn: [Apache-2.0](https://github.com/longhorn/charts/blob/v1.13.x/LICENSE); ui-policy: [Apache-2.0](https://github.com/zeabur-oss/catalog/blob/main/LICENSE) (catalogue) | 38 | 38599 |
| mariadb-operator | `mariadb-operator.yaml` | mariadb-operator-crds@26.10.2, mariadb-operator@26.10.2 | [MIT](https://github.com/mariadb-operator/mariadb-operator/blob/main/LICENSE), notice in `LICENSE-mariadb-operator.txt` | 16 | 19984 |
| metrics-server | `metrics-server.yaml` | network-policies@inline, metrics-server@3.14.0 | [Apache-2.0](https://github.com/kubernetes-sigs/metrics-server/blob/master/LICENSE) | 10 | 7365 |
| moco | `moco.yaml` | moco@0.29.0 | [Apache-2.0](https://github.com/cybozu-go/moco/blob/main/LICENSE) | 20 | 17121 |
| percona-mongodb | `percona-mongodb.yaml` | psmdb-operator-crds@1.24.0, psmdb-operator@1.24.0 | [Apache-2.0](https://github.com/percona/percona-helm-charts/blob/main/LICENSE) | 4 | 6905 |
| reloader | `reloader.yaml` | reloader@2.2.21 | [Apache-2.0](https://github.com/stakater/Reloader/blob/master/LICENSE) | 6 | 6888 |
| request-metrics | `request-metrics.yaml` | rules@inline | [Apache-2.0](https://github.com/zeabur-oss/catalog/blob/main/LICENSE) (catalogue) | 2 | 2981 |
| seaweedfs-operator | `seaweedfs-operator.yaml` | seaweedfs-operator@0.2.2 | [Apache-2.0](https://github.com/seaweedfs/seaweedfs-operator/blob/master/LICENSE) | 14 | 13667 |
| system-upgrade-controller | `system-upgrade-controller.yaml` | crds@v0.21.1, controller@v0.21.1 | [Apache-2.0](https://github.com/rancher/system-upgrade-controller/blob/master/LICENSE) | 10 | 6856 |
| tailscale-operator | `tailscale-operator.yaml` | tailscale-operator@1.106.5 | [BSD-3-Clause](https://github.com/tailscale/tailscale/blob/main/LICENSE) | 8 | 8113 |
| traefik | `traefik.yaml` | gateway-api-crds@v1.7.0, traefik-crds@43.3.0, traefik@43.3.0 | gateway-api-crds: [Apache-2.0](https://github.com/kubernetes-sigs/gateway-api/blob/main/LICENSE); traefik: [Apache-2.0](https://github.com/traefik/traefik-helm-chart/blob/master/LICENSE) | 11 | 14186 |
| trivy-operator | `trivy-operator.yaml` | trivy-operator-crds@0.37.0, trivy-operator@0.39.0 | [Apache-2.0](https://github.com/aquasecurity/trivy-operator/blob/main/LICENSE), NOTICE in `LICENSE-trivy-operator-NOTICE.txt` | 21 | 67120 |
| velero | `velero.yaml` | velero@12.2.6 | [Apache-2.0](https://github.com/vmware-tanzu/helm-charts/blob/main/LICENSE) | 12 | 11067 |
| vertical-pod-autoscaler | `vertical-pod-autoscaler.yaml` | vpa@0.18.0 | [Apache-2.0](https://github.com/kubernetes/autoscaler/blob/master/LICENSE) | 15 | 14362 |
| victoria-logs | `victoria-logs.yaml` | logs@inline | [Apache-2.0](https://github.com/zeabur-oss/catalog/blob/main/LICENSE) (catalogue) | 2 | 2241 |
| victoria-metrics-operator | `victoria-metrics-operator.yaml` | operator@0.69.0 | [Apache-2.0](https://github.com/VictoriaMetrics/helm-charts/blob/master/LICENSE) | 18 | 43685 |
| victoria-metrics | `victoria-metrics.yaml` | k8s-stack@0.100.2, alertmanager-access@inline | [Apache-2.0](https://github.com/VictoriaMetrics/helm-charts/blob/master/LICENSE) | 28 | 45101 |
| zeabur-builder | `zeabur-builder.yaml` | network-policies@inline, tls@inline, zot@0.2.2, builder@0.3.9 | tls: [Apache-2.0](https://github.com/zeabur-oss/catalog/blob/main/LICENSE) (catalogue); zot: [Apache-2.0](https://github.com/project-zot/helm-charts/blob/main/LICENSE); builder: [Apache-2.0](https://github.com/zeabur-oss/builder/blob/main/LICENSE) | 39 | 120162 |

Total: 721871 bytes.
