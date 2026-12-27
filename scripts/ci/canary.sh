#!/usr/bin/env bash
# Project history on a disposable cluster. Set ZEABUR_CI_KEEP=1 to keep the cluster.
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
./scripts/dev-cluster.sh up
export KUBECONFIG="$PWD/target/dev-cluster/kubeconfig"
install victoria-metrics-operator observability
install victoria-logs observability
# The log store and its collector report operational once they are up.
kubectl -n observability wait vlsingle/victoria-logs --for=jsonpath='{.status.updateStatus}'=operational --timeout=300s
kubectl -n observability wait vlagent/collector --for=jsonpath='{.status.updateStatus}'=operational --timeout=300s
install victoria-metrics observability
kubectl -n observability wait vmsingle/vm-victoria-metrics-k8s-stack --for=jsonpath='{.status.updateStatus}'=operational --timeout=300s
for policy in zeabur-log-store zeabur-metrics-store; do
  cargo run -q --locked -p zeabur-model --example store-policy -- "$policy" zeabur | kubectl apply -f -
done
./scripts/e2e-history.sh
