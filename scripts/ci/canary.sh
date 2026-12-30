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
  curl --max-time 60 -fsSL -o "$work/component.json" "${ZEABUR_CATALOG_URL:-https://oss-catalog.zeabur.com/v4/}components/$1.json"
  cargo run -q --locked -p zeabur-catalog --example install -- "$work/component.json" >"$work/install.sh"
  (cd "$work" && bash -euo pipefail install.sh)
  kubectl label namespace "$2" zeabur.com/platform=true --overwrite
  kubectl -n "$2" wait deployment --all --for=condition=Available --timeout=300s
}

# What tells why the script failed, before the cluster goes away.
failure_context() {
  local namespace job
  echo "--- failure context"
  kubectl get pods -A -o wide || true
  kubectl get events -A --sort-by=.lastTimestamp || true
  while read -r namespace job; do
    echo "--- failed Job $namespace/$job"
    kubectl -n "$namespace" describe job "$job" || true
    kubectl -n "$namespace" logs -l "batch.kubernetes.io/job-name=$job" --all-containers --prefix --tail=200 || true
  done < <(kubectl get jobs -A -o json | jq -r '.items[]
    | select(any(.status.conditions[]?; .type == "Failed" and .status == "True"))
    | "\(.metadata.namespace) \(.metadata.name)"')
}

finish() {
  local status=$?
  if ((status != 0)) && [[ -s "$KUBECONFIG" ]]; then
    failure_context >&2
  fi
  [[ -n "${ZEABUR_CI_KEEP:-}" ]] || ./scripts/dev-cluster.sh down
  exit "$status"
}

export KUBECONFIG="$PWD/target/dev-cluster/kubeconfig"
trap finish EXIT
trap 'exit 143' TERM
./scripts/dev-cluster.sh up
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
# The stores' charts, which came after what `up` printed.
helm list -A
./scripts/e2e-history.sh
