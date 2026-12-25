#!/usr/bin/env bash
# Zeabur Proxy's canary (xtask/src/e2e_proxy.rs) against the real VictoriaLogs, on the development
# cluster with Zeabur Proxy: the catalog's VictoriaMetrics operator and VictoriaLogs go in as the
# Helm commands Zeabur Catalog gives. The cluster is deleted at the end; ZEABUR_CI_KEEP=1 keeps it.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/lib.sh

# The catalog's commands for the component `$1` (its id in Zeabur Catalog's API), then the
# deployments of namespace `$2`.
install() {
  local work
  work=$(mktemp -d)
  curl -fsSL -o "$work/component.json" "${ZEABUR_CATALOG_URL:-https://oss-catalog.zeabur.com/v3/}components/$1.json"
  cargo run -q --locked -p zeabur-catalog --example install -- "$work/component.json" >"$work/install.sh"
  (cd "$work" && bash -euo pipefail install.sh)
  kubectl label namespace "$2" zeabur.com/platform=true --overwrite
  kubectl -n "$2" wait deployment --all --for=condition=Available --timeout=300s
}

if [[ -z "${ZEABUR_CI_KEEP:-}" ]]; then
  trap './scripts/dev-cluster.sh down' EXIT
fi
# Zeabur and its proxy, with cert-manager, which the operator takes its certificate from.
./scripts/dev-cluster.sh up
export KUBECONFIG="$PWD/target/dev-cluster/kubeconfig"
install victoria-metrics-operator observability
install victoria-logs observability
# The log store and its collector report operational once they are up.
kubectl -n observability wait vlsingle/victoria-logs --for=jsonpath='{.status.updateStatus}'=operational --timeout=300s
kubectl -n observability wait vlagent/collector --for=jsonpath='{.status.updateStatus}'=operational --timeout=300s
# The policy Zeabur suggests for the log store, as a cluster admin applies it from the cluster page.
cargo run -q --locked -p zeabur-model --example store-policy -- zeabur-log-store zeabur | kubectl apply -f -
cargo xtask e2e-proxy
