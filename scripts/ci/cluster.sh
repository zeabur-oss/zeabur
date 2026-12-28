#!/usr/bin/env bash
# Integration tests (JSON Patch writes, dry run, identity, revocation) and `zeaburctl doctor` on the
# development cluster (scripts/dev-cluster.sh, which also reads K3S_IMAGE and
# ZEABUR_REGISTRY_MIRRORS). The cluster is deleted at the end; ZEABUR_CI_KEEP=1 keeps it.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/lib.sh

# As k3d's cluster admin, with no Zeabur dashboard and no Zeabur Identity: nothing critical, the Identity
# checks skipped; the exit code is
# the most serious status in the JSON (crates/zeaburctl/README.md).
check_doctor() {
  cargo build --locked -p zeaburctl --no-default-features
  local code=0 expected
  ./target/debug/zeaburctl doctor --output json >target/doctor.json || code=$?
  cat target/doctor.json
  [[ $code -eq 0 || $code -eq 1 ]] || { echo "unexpected exit code $code"; return 1; }
  jq -e '
    def status(name): .checks[] | select(.name == name) | .status;
    (.checks | map(.name)) == ["cluster-version", "components", "cluster-gaps", "setup-rights",
      "zeabur-identity-installed", "zeabur-identity-client", "zeabur-identity-user", "zeabur-identity-issuer-trust"]
    and all(.checks[]; (.status | IN("ok", "warning", "critical", "skipped", "error"))
      and (.findings | type == "array") and (.fix == null or (.fix | type == "string")))
    and status("setup-rights") == "ok"
    and (status("components") | IN("ok", "warning"))
    and status("zeabur-identity-installed") == "skipped"
    and status("zeabur-identity-client") == "skipped"
    and status("zeabur-identity-user") == "skipped"
  ' target/doctor.json
  expected=$(jq '.checks | map(.status)
    | if any(. == "critical") then 2 elif any(. == "warning") then 1
      elif any(. == "error") then 3 else 0 end' target/doctor.json)
  [[ $code -eq $expected ]] || { echo "exit code $code, expected $expected"; return 1; }
}

if [[ -z "${ZEABUR_CI_KEEP:-}" ]]; then
  trap './scripts/dev-cluster.sh down' EXIT
fi
# Bare: the cluster tests' people are no admins, whom Zeabur's admission policy would stop.
# Compare sandbox timings on passing and failing runners before the node is removed (#1681).
sandbox_log() {
  [[ ${GITHUB_ACTIONS:-} == true ]] || return 0
  echo "::group::k3s sandbox startup (${RUNNER_ARCH:-unknown}, ${ImageOS:-unknown} ${ImageVersion:-unknown})"
  docker exec k3d-zeabur-dev-server-0 tail -n 2000 /var/lib/rancher/k3s/agent/containerd/containerd.log \
    | grep -E 'RunPodSandbox|StopPodSandbox|RemovePodSandbox|failed to reserve sandbox name' \
    | tail -n 100 || echo 'No sandbox trace available'
  echo "::endgroup::"
}

./scripts/dev-cluster.sh up --profile bare || {
  status=$?
  sandbox_log
  exit "$status"
}
sandbox_log
export KUBECONFIG="$PWD/target/dev-cluster/kubeconfig"
echo 'SKIP two-instance MySQL template test (bare cluster has no MOCO)'
cargo nextest run --locked --run-ignored only -E 'binary(kubernetes)'
check_doctor

# Review the chart on the bare cluster after the other tests. Only the RBAC objects are needed.
chart=deploy/chart/zeabur
[[ -d "$chart/charts" ]] || helm dependency build "$chart"
kubectl create namespace zeabur
helm template zeabur "$chart" -n zeabur -f "$chart/ci/minimal-values.yaml" \
  --set ownAccess.terminals=false,ownAccess.catalogCopy=false,ownAccess.projectHistory=false \
  --set-json 'components.install=[]' | \
  yq 'select(.kind == "Namespace" or .kind == "ServiceAccount" or .apiVersion == "rbac.authorization.k8s.io/v1")' | kubectl apply -f -

# kubectl would check the format itself first, which needs rights that these accounts do not have.
review() {
  local scope=$1
  shift
  jq -n --arg ns "$scope" '{apiVersion:"authorization.k8s.io/v1",kind:"SelfSubjectRulesReview",spec:{namespace:$ns}}' |
    kubectl --request-timeout=15s "$@" --as-group=system:authenticated create --validate=false -f - -o json |
    jq -ceS '.status | if .incomplete or .evaluationError then error("incomplete rules review")
      else [.resourceRules, .nonResourceRules] | map(sort | unique) end'
}

# With each of its own rights turned off, the server can do what any service account can.
account=$(kubectl -n zeabur get serviceaccount zeabur -o name)
[[ "$account" == serviceaccount/zeabur ]]
namespaces=$(kubectl get namespaces -o jsonpath='{.items[*].metadata.name}')
for scope in $namespaces; do
  nobody=$(review "$scope" --as=system:serviceaccount:default:nobody --as-group=system:serviceaccounts)
  server=$(review "$scope" --as=system:serviceaccount:zeabur:zeabur \
    --as-group=system:serviceaccounts --as-group=system:serviceaccounts:zeabur)
  diff -u <(echo "$nobody") <(echo "$server") || { echo "Unexpected server permissions in $scope"; exit 1; }
done

# The upgrade scripts start from a cluster without the chart's objects.
./scripts/dev-cluster.sh down
./scripts/dev-cluster.sh up --profile bare
./scripts/upgrade/v0.4/test.sh
