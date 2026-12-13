#!/usr/bin/env bash
# Run from the development shell on a fresh, disposable K3s cluster. This installs Helm
# releases, scales a controller to zero, and leaves the cluster for inspection.
# Build the catalog with "zeabur-catalog api --version 0.0.0 --out DIR" first.
set -euo pipefail
: "${KUBECONFIG:?point to the disposable cluster}"
: "${ZEABUR_CATALOG_API:?catalog output directory containing v3/}"
[[ ${1:-} == --disposable && $(kubectl get ns -o name | sort) == $'namespace/default\nnamespace/kube-node-lease\nnamespace/kube-public\nnamespace/kube-system' ]] ||
  { echo "Requires --disposable and a fresh cluster" >&2; exit 1; }

umask 077
export SEAWEED_TEST_DIR
SEAWEED_TEST_DIR=$(mktemp -d)
dir=$SEAWEED_TEST_DIR
operator=seaweedfs-operator
trap 'rm -f "$dir"/{red,blue,green,server,amber}' EXIT
runner=(cargo)
if command -v kache >/dev/null; then runner=(kache cargo --); fi
trial() {
  "${runner[@]}" test -p zeabur-api --lib "seaweed::tests::$1" -- --ignored --exact
}
project() {
  local ns=$1
  kubectl create namespace "$ns"
  kubectl create serviceaccount -n "$ns" developer
  kubectl create rolebinding -n "$ns" storage --clusterrole=zeabur-project-developer --serviceaccount="$ns:developer"
  kubectl create token -n "$ns" developer >"$dir/$ns"
}
changes() {
  (cd web && STORE="$1" bun -e '
    import {createObjectStorage} from "./src/model/object-storage"
    console.log(JSON.stringify(createObjectStorage({name:process.env.STORE,storage:"2Gi",buckets:["example"]})))
  ')
}

# Read credentials from the project, keeping them out of argv and logs.
probe() (
  local ns=$1 store=$2 access secret port
  : >"$dir/forward"
  kubectl -n "$ns" port-forward "svc/$store-s3" :8333 --address 127.0.0.1 >"$dir/forward" &
  local forward=$!
  trap 'kill "$forward" 2>/dev/null || true' EXIT
  for _ in {1..60}; do
    port=$(sed -n 's/^Forwarding from 127.0.0.1:\([0-9]*\) .*/\1/p' "$dir/forward")
    [[ -n $port ]] && break
    sleep 1
  done
  [[ -n $port ]]
  access=$(kubectl get secret -n "$ns" "$store-app" -o jsonpath='{.data.accessKey}' | base64 -d)
  secret=$(kubectl get secret -n "$ns" "$store-app" -o jsonpath='{.data.secretKey}' | base64 -d)
  s3() {
    printf 'user = "%s:%s"\n' "$access" "$secret" | curl -K - --aws-sigv4 aws:amz:us-east-1:s3 \
      -fsS --retry 8 --retry-all-errors --retry-delay 3 "$@" "http://127.0.0.1:$port/example/probe"
  }
  if [[ $3 == write ]]; then s3 -X PUT -d preserved; fi
  [[ $(s3) == preserved ]]
)

kubectl create ns zeabur
kubectl create sa -n zeabur zeabur
helm template zeabur deploy/chart/zeabur -n zeabur -f deploy/chart/zeabur/ci/full-values.yaml \
  -s templates/seaweed-watch.yaml -s templates/member-roles.yaml | kubectl apply -f -
kubectl create token -n zeabur zeabur >"$dir/server"
kubectl create ns unrelated
project red
helm install "$operator" "$operator" --repo https://seaweedfs.github.io/seaweedfs-operator/ \
  --version 0.1.49 -n "$operator" --create-namespace --wait
changes lake | jq '{apiVersion:"v1",kind:"List",items:map(.object)}' | kubectl create -n red -f -
kubectl wait -n red --for=jsonpath='{.status.phase}'=Ready bucket/lake-example --timeout=10m
kubectl wait -n red --for=jsonpath='{.status.phase}'=Ready s3credentials/lake-app --timeout=10m
probe red lake write
key_uid=$(kubectl get secret -n red lake-app -o jsonpath='{.metadata.uid}')
kubectl apply --server-side --field-manager=zeabur-settings -f - <<YAML
apiVersion: helm.cattle.io/v1
kind: HelmChartConfig
metadata:
  name: $operator
  namespace: kube-system
  labels: {app.kubernetes.io/managed-by: zeabur, catalog.zeabur.com/component: $operator}
spec:
  failurePolicy: retry
  values:
    watchNamespaces: [red]
    zeaburWatchUIDs: {red: "$(kubectl get ns red -o jsonpath='{.metadata.uid}')"}
    rbac: {create: true, clusterWide: false}
---
apiVersion: helm.cattle.io/v1
kind: HelmChart
metadata:
  name: $operator
  namespace: kube-system
  labels: {app.kubernetes.io/managed-by: zeabur, catalog.zeabur.com/component: $operator}
spec:
  chart: $operator
  repo: https://seaweedfs.github.io/seaweedfs-operator/
  version: 0.2.1
  failurePolicy: abort
  targetNamespace: $operator
YAML
kubectl wait --for=create -n red role/seaweedfs-operator-manager-role --timeout=5m
project blue
project green
trial scoped_projects
[[ $(kubectl get secret -n red lake-app -o jsonpath='{.metadata.uid}') == "$key_uid" ]]
probe red lake read
for verb in get create patch update delete; do
  [[ $(kubectl auth can-i "$verb" secrets -n unrelated --as="system:serviceaccount:$operator:$operator") == no ]]
done
kubectl delete ns green
kubectl create ns green
trial recreated_namespace_does_not_inherit_access
project amber
changes river >"$dir/changes"
trial member_creates_first_store
kubectl wait -n amber --for=jsonpath='{.status.phase}'=Ready bucket/river-example --timeout=10m
kubectl wait -n amber --for=jsonpath='{.status.phase}'=Ready s3credentials/river-app --timeout=10m

probe amber river write
mkdir -p "$dir/api/v3"
cp -R "$ZEABUR_CATALOG_API/v3/." "$dir/api/v3/"
gateway=https://github.com/kubernetes-sigs/gateway-api/releases/download/v1.7.0/standard-install.yaml
mkdir -p "$dir/api/v3/${gateway%/*}"
curl -fsSL "$gateway" -o "$dir/api/v3/$gateway"
trial component_plan_shows_the_preserved_watch

kubectl scale deployment -n "$operator" "$operator" --replicas=0
status=0
trial stalled_rollout_is_retryable || status=$?
kubectl scale deployment -n "$operator" "$operator" --replicas=1
kubectl rollout status -n "$operator" "deployment/$operator" --timeout=3m
exit "$status"
