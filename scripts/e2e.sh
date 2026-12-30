#!/usr/bin/env bash
# Zeabur in a cluster, end to end, on the development cluster (scripts/dev-cluster.sh: Zeabur
# Identity from its manifests and Zeabur from its chart, behind Traefik over HTTPS): a browser
# (web/e2e/full) enrols a passkey, signs in, confirms a terminal with the passkey again, runs a
# command, then reads and changes with admin rights; an admin invites a Developer and a Viewer,
# who each see what their role allows. Then, from the outside: Zeabur's service account can do
# nothing a fresh one cannot, the idle pod stays within its memory budget, and removing Zeabur
# leaves the cluster as it was. On the full profile, a Developer's kubeconfig also deploys from Git
# with kubectl alone (scripts/e2e-git.sh).
#
# Run on Linux with Docker and Nix; it uses this machine's port 443. Arguments go to
# `dev-cluster.sh up` (`--profile full`, `--identity-src <dir>`). The cluster is deleted at the
# end; ZEABUR_E2E_KEEP=1 keeps it, with Zeabur, and skips the removal check.
#   scripts/e2e.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
if [[ -z "${ZEABUR_CA_BUNDLE:-}" ]]; then
  exec nix develop "$root" --command "$0" "$@"
fi
source "$root/scripts/wait.sh"
source "$root/scripts/idle-memory.sh"
state="$root/target/dev-cluster"
namespace=zeabur             # Zeabur's release
project=zeabur-e2e           # the project the browser opens (web/e2e/manifests/talker.yaml)
export KUBECONFIG="$state/kubeconfig"

finish() {
  local status=$?
  if ((status != 0)) && [[ -s "$KUBECONFIG" ]]; then
    echo "--- failure context" >&2
    kubectl get pods,events -A -o wide >&2 || true
    # A refused connection inside the cluster: kube-proxy rejects one to a Service with no ready
    # endpoint, and k3s' network policy controller one to a pod no NetworkPolicy lets it reach.
    kubectl get endpointslices,networkpolicies -A -o wide >&2 || true
    kubectl get pods -A -o jsonpath='{range .items[*]}{.metadata.namespace}/{.metadata.name} Ready={range .status.conditions[?(@.type=="Ready")]}{.status} since {.lastTransitionTime}{end}{"\n"}{end}' >&2 || true
    for node in $(kubectl get nodes -o jsonpath='{.items[*].metadata.name}'); do
      echo "--- REJECT rules on $node, with packet and byte counts" >&2
      docker exec "$node" iptables-save -c 2>&1 | rg REJECT >&2 || true
      docker logs "$node" 2>&1 | rg -i 'netpol|network ?polic|proxier' | tail -n 50 >&2 || true
    done
    kubectl -n "$namespace" logs deploy/zeabur --tail=200 >&2 || true
    kubectl -n zeabur-identity logs deploy/zeabur-identity --tail=200 >&2 || true
    # The database operators of the full profile: what they say of a backup or a restore.
    for operator in cnpg-system psmdb-operator moco-system mariadb-operator; do
      for pod in $(kubectl -n "$operator" get pods -o name 2>/dev/null); do
        echo "--- $operator $pod" >&2
        kubectl -n "$operator" logs "$pod" --all-containers --since=30m 2>&1 |
          rg -i 'error|restor' | tail -n 80 | cut -c1-600 >&2 || true
      done
    done
    kubectl get mariadbs,restores.k8s.mariadb.com -A -o yaml >&2 2>/dev/null || true
    for context in "$state"/results/*/error-context.md; do
      [[ -f "$context" ]] && cat "$context" >&2
    done
  fi
  [[ -n "${ZEABUR_E2E_KEEP:-}" ]] || "$root/scripts/dev-cluster.sh" down
  exit "$status"
}
trap finish EXIT
trap 'exit 143' TERM

"$root/scripts/dev-cluster.sh" up "$@"

# --- The browser ----------------------------------------------------------------------------------
# Serve whoami from the dev registry as a single manifest. Otherwise containerd has to
# fall through the empty mirror to Docker Hub for both the index and its platform manifest.
if [[ -z "${ZEABUR_E2E_IMAGE:-}" ]]; then
  export ZEABUR_E2E_IMAGE=traefik/whoami:v1.10.3
  platform=$(kubectl get nodes -o jsonpath='{.items[0].status.nodeInfo.operatingSystem}/{.items[0].status.nodeInfo.architecture}')
  address=$(docker port zeabur-dev-registry 5000/tcp)
  address=${address%%$'\n'*}
  timeout 5m crane copy --platform "$platform" "$ZEABUR_E2E_IMAGE" "127.0.0.1:${address##*:}/$ZEABUR_E2E_IMAGE"
fi

# The e2e users, made from scratch, and web/e2e/full.
"$root/scripts/e2e-browser.sh"
# The restart the browser confirmed reached the cluster.
restarted=$(kubectl -n "$project" get deployment/talker \
  -o jsonpath='{.spec.template.metadata.annotations.kubectl\.kubernetes\.io/restartedAt}')
[[ -n "$restarted" ]] || { echo "error: deployment/talker was not restarted" >&2; exit 1; }

# --- Zeabur's own rights: none beyond what any service account has, except -----
# --- Zeabur's pods in the terminal namespace and its catalog ConfigMap -----------------------------
# kubectl adds no groups to --as; these are the ones a service account's token carries. A name
# no object has stands for a fresh service account, to which only the cluster's defaults apply.
groups=(--as-group=system:serviceaccounts "--as-group=system:serviceaccounts:$namespace"
  --as-group=system:authenticated)
as_fresh=("--as=system:serviceaccount:$namespace:zeabur-e2e-fresh" "${groups[@]}")
as_zeabur=("--as=system:serviceaccount:$namespace:zeabur" "${groups[@]}")
impersonate=$(kubectl auth can-i impersonate users "${as_zeabur[@]}" || true)
if [[ "$impersonate" != no ]]; then
  echo "error: service account zeabur may impersonate users ($impersonate)" >&2
  exit 1
fi
for scope in "$namespace" default "$project" kube-system; do
  # The server's own Roles in the release namespace.
  if ! diff -w <(kubectl auth can-i --list -n "$scope" "${as_zeabur[@]}" |
    rg -v '^configmaps +\[\] +\[zeabur-catalog\] +\[get patch\]' |
    rg -v '^(logs|metrics)[.]history[.]zeabur[.]com +\[\] +\[\] +\[get\]') \
    <(kubectl auth can-i --list -n "$scope" "${as_fresh[@]}"); then
    echo "error: service account zeabur has rights a fresh one lacks (namespace $scope)" >&2
    exit 1
  fi
done
echo "service account zeabur: only the expected release permissions"
for right in "create pods" "create pods/exec" "delete pods"; do
  if [[ "$(kubectl auth can-i "${right% *}" "${right#* }" -n zeabur-terminals "${as_zeabur[@]}" || true)" != yes ]]; then
    echo "error: Zeabur may not $right in zeabur-terminals" >&2
    exit 1
  fi
done
for right in "create secrets" "create rolebindings" "patch pods"; do
  if [[ "$(kubectl auth can-i "${right% *}" "${right#* }" -n zeabur-terminals "${as_zeabur[@]}" || true)" != no ]]; then
    echo "error: Zeabur may $right in zeabur-terminals" >&2
    exit 1
  fi
done
echo "service account zeabur: tools pod permissions checked"

# --- An API token with Developer in the project (docs/reference/api-tokens.mdx) ----------------------
# Made as the Members page makes one (crates/zeabur-api/src/members/), then used on its own: the
# automation the docs show works, and nothing outside its project does.
token_name=e2e-ci
kubectl apply -f - >/dev/null <<YAML
apiVersion: v1
kind: ServiceAccount
metadata:
  name: $token_name
  namespace: zeabur-api-tokens
  labels: {app.kubernetes.io/managed-by: zeabur, zeabur.com/api-token: $token_name}
automountServiceAccountToken: false
---
apiVersion: rbac.authorization.k8s.io/v1
kind: RoleBinding
metadata:
  name: zeabur-api-token-$token_name
  namespace: $project
  labels: {app.kubernetes.io/managed-by: zeabur, zeabur.com/api-token: $token_name}
roleRef: {apiGroup: rbac.authorization.k8s.io, kind: ClusterRole, name: zeabur-project-developer}
subjects: [{kind: ServiceAccount, name: $token_name, namespace: zeabur-api-tokens}]
---
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRoleBinding
metadata:
  name: zeabur-api-token-$token_name
  labels: {app.kubernetes.io/managed-by: zeabur, zeabur.com/api-token: $token_name}
roleRef: {apiGroup: rbac.authorization.k8s.io, kind: ClusterRole, name: zeabur-member}
subjects: [{kind: ServiceAccount, name: $token_name, namespace: zeabur-api-tokens}]
YAML
token=$(kubectl -n zeabur-api-tokens create token "$token_name" --duration=1h)
# Its own kubeconfig: kube-apiserver's address and CA, and the token, without the admin's certificate.
token_config="$state/api-token.kubeconfig"
kubectl config view --raw --minify -o json | jq --arg token "$token" --arg ns "$project" '{
  apiVersion: "v1", kind: "Config", clusters: .clusters,
  users: [{name: "token", user: {token: $token}}],
  contexts: [{name: "token", context: {cluster: .clusters[0].name, user: "token", namespace: $ns}}],
  "current-context": "token"}' >"$token_config"
kt() { KUBECONFIG="$token_config" kubectl "$@"; }
[[ "$(kt auth whoami -o jsonpath='{.status.userInfo.username}')" == "system:serviceaccount:zeabur-api-tokens:$token_name" ]] ||
  { echo "error: the API token is not its ServiceAccount" >&2; exit 1; }
kt create deployment token-probe --image=busybox:1.37 --replicas=0 >/dev/null
kt set image deployment/token-probe busybox=busybox:1.36 >/dev/null
kt create secret generic token-probe --from-literal=LOG_LEVEL=info >/dev/null
kt patch secret token-probe --type=merge -p '{"stringData": {"LOG_LEVEL": "debug"}}' >/dev/null
kt set env deployment/token-probe --from=secret/token-probe >/dev/null
kt logs deployment/talker --tail=1 >/dev/null
kt exec deployment/talker -- true
kt rollout restart deployment/talker >/dev/null
wait_for "$project" kubectl -n "$project" rollout status deployment/talker --timeout=180s
if kubectl get crd builds.builder.zeabur.com >/dev/null 2>&1; then
  [[ "$(kt auth can-i create buildruns.builder.zeabur.com)" == yes ]] ||
    { echo "error: the API token may not build again" >&2; exit 1; }
  for build in $(kubectl -n "$project" get builds.builder.zeabur.com -o jsonpath='{.items[*].metadata.name}'); do
    jq -n --arg build "$build" '{apiVersion: "builder.zeabur.com/v1alpha1", kind: "BuildRun",
      metadata: {name: "\($build)-token"}, spec: {buildRef: $build}}' | kt create -f - >/dev/null
  done
fi
refused_token=(
  "create namespace token-probe"
  "-n zeabur-e2e-second get deployments"
  "label nodes --all zeabur.com/token-probe=1"
  "-n zeabur-api-tokens get serviceaccounts"
  "-n zeabur-api-tokens create token $token_name"
  "-n zeabur-api-tokens run token-probe --image=busybox:1.37"
)
for case in "${refused_token[@]}"; do
  # shellcheck disable=SC2086 # each case is words
  if out=$(kt $case 2>&1); then
    echo "error: the API token may: $case" >&2
    exit 1
  fi
  [[ "$out" == *Forbidden* || "$out" == *forbidden* ]] || { echo "error: unexpected refusal of $case: $out" >&2; exit 1; }
done
# zeaburctl and kubectl with the token's kubeconfig only (docs/deploy/from-outside.mdx). zeaburctl
# up doesn't name the project: the context's namespace is the default.
cargo build -q --locked --no-default-features -p zeaburctl --manifest-path "$root/Cargo.toml"
zc() { KUBECONFIG="$token_config" "$root/target/debug/zeaburctl" "$@"; }
kt create deployment token-web --image=docker.io/traefik/whoami:v1.10 --port=80 >/dev/null
kt expose deployment token-web --port=80 >/dev/null
wait_for "$project" kubectl -n "$project" rollout status deployment/token-web --timeout=180s
# The port-forward a database page shows (web/src/model/databases.ts, `outside`). Not through kt:
# $! must be the pid of kubectl itself, or kill leaves it listening.
# It ends on the first refused connection, so it starts again while the container doesn't listen yet.
: >"$state/connect.log"
connect='' answered=
for _ in $(seq 30); do
  if [[ -z "$connect" ]] || ! kill -0 "$connect" 2>/dev/null; then
    KUBECONFIG="$token_config" kubectl -n "$project" port-forward svc/token-web 18080:80 >>"$state/connect.log" 2>&1 &
    connect=$!
  fi
  if curl --max-time 10 -fsS http://127.0.0.1:18080/ 2>/dev/null | rg -q '^Hostname: token-web-'; then answered=1; break; fi
  sleep 1
done
kill "$connect" 2>/dev/null || true
wait "$connect" 2>/dev/null || true
[[ -n "$answered" ]] || { cat "$state/connect.log" >&2; echo "error: kubectl port-forward did not reach token-web" >&2; exit 1; }
if kubectl get crd builds.builder.zeabur.com >/dev/null 2>&1; then
  # As saving the token's access makes it (crates/zeabur-api/src/members/access.rs).
  kubectl apply -f - >/dev/null <<YAML
apiVersion: rbac.authorization.k8s.io/v1
kind: RoleBinding
metadata:
  name: zeabur-registry-zeabur-api-token-$token_name
  namespace: zot
  labels: {app.kubernetes.io/managed-by: zeabur, zeabur.com/api-token: $token_name}
roleRef: {apiGroup: rbac.authorization.k8s.io, kind: ClusterRole, name: zeabur-registry-client}
subjects: [{kind: ServiceAccount, name: $token_name, namespace: zeabur-api-tokens}]
YAML
  site=$(mktemp -d)
  echo "FROM docker.io/traefik/whoami:v1.10" >"$site/Dockerfile"
  zc up "$site" --service token-up --port 80 --method dockerfile --yes
  rm -rf "$site"
  wait_for "$project" kubectl -n "$project" wait --for=create deployment/token-up --timeout=60s
  wait_for "$project" kubectl -n "$project" rollout status deployment/token-up --timeout=900s
  kubectl -n "$project" delete deployment/token-up service/token-up builds.builder.zeabur.com/token-up \
    --ignore-not-found --timeout=180s >/dev/null
  # A deploy from Git with the token's kubeconfig only, as docs/deploy/kubectl.mdx teaches.
  "$root/scripts/e2e-git.sh" "$project" "$token_config"
fi
# A Middleware of a type that uses Traefik's own rights is an administrator's to create
# (the chart's templates/middleware-policy.yaml).
if kubectl get crd middlewares.traefik.io >/dev/null 2>&1; then
  middleware() { # $1 = kubectl or kt, $2 = spec
    jq -n --arg ns "$project" --argjson spec "$2" '{apiVersion: "traefik.io/v1alpha1", kind: "Middleware",
      metadata: {name: "token-probe", namespace: $ns}, spec: $spec}' |
      "$1" create --dry-run=server -f - 2>&1
  }
  forward='{"forwardAuth": {"address": "http://auth.example.test"}}'
  for spec in "$forward" '{"plugin": {"any": {"key": "value"}}}'; do
    if out=$(middleware kt "$spec"); then
      echo "error: the API token may create the Middleware $spec" >&2
      exit 1
    fi
    [[ "$out" == *zeabur-project-middlewares* ]] || { echo "error: unexpected refusal: $out" >&2; exit 1; }
  done
  out=$(middleware kt '{"ipAllowList": {"sourceRange": ["203.0.113.0/24"]}}') ||
    { echo "error: the API token may not create an IP limit: $out" >&2; exit 1; }
  out=$(middleware kubectl "$forward") ||
    { echo "error: an administrator may not create a forwardAuth Middleware: $out" >&2; exit 1; }
fi
kubectl -n "$project" delete deployment/token-probe secret/token-probe deployment/token-web service/token-web --timeout=180s >/dev/null
kubectl delete rolebindings,clusterrolebindings -A -l "zeabur.com/api-token=$token_name" --timeout=60s >/dev/null
kubectl -n zeabur-api-tokens delete serviceaccount "$token_name" --timeout=60s >/dev/null
rm -f "$token_config"
echo "API token: Developer work and zeaburctl in its project, refused elsewhere"

# --- Domains of the system namespaces (the chart's templates/system-hosts.yaml) -------------------
# A project cannot take Zeabur's or Zeabur Identity's domain, or every domain; it can use its own.
admit() { # $1 = kind, $2 = spec as JSON
  jq -n --arg ns "$project" --arg kind "$1" --argjson spec "$2" '{kind: $kind, spec: $spec,
    apiVersion: (if $kind == "Ingress" then "networking.k8s.io/v1" else "gateway.networking.k8s.io/v1" end),
    metadata: {name: "zeabur-e2e-host", namespace: $ns}}' | kubectl apply --dry-run=server -f - 2>&1
}
backend='{"paths": [{"path": "/x", "pathType": "Prefix", "backend": {"service": {"name": "talker", "port": {"number": 80}}}}]}'
refused=(
  "Ingress|{\"rules\": [{\"host\": \"zeabur.localhost\", \"http\": $backend}]}"
  "Ingress|{\"rules\": [{\"host\": \"identity.localhost\", \"http\": $backend}]}"
  "Ingress|{\"rules\": [{\"http\": $backend}]}"
  "Ingress|{\"rules\": [{\"host\": \"*.localhost\", \"http\": $backend}]}"
  "Ingress|{\"tls\": [{\"hosts\": [\"zeabur.localhost\"]}], \"rules\": [{\"host\": \"shop.localhost\", \"http\": $backend}]}"
  "Ingress|{\"defaultBackend\": {\"service\": {\"name\": \"talker\", \"port\": {\"number\": 80}}}}"
)
if kubectl get crd httproutes.gateway.networking.k8s.io >/dev/null 2>&1; then
  refused+=("HTTPRoute|{\"rules\": [{}]}" "HTTPRoute|{\"hostnames\": [\"*.localhost\"], \"rules\": [{}]}")
fi
for case in "${refused[@]}"; do
  if out=$(admit "${case%%|*}" "${case#*|}"); then
    echo "error: the cluster accepted ${case#*|} in $project: $out" >&2
    exit 1
  fi
  [[ "$out" == *zeabur-system-hosts* ]] || { echo "error: unexpected refusal: $out" >&2; exit 1; }
done
out=$(admit Ingress "{\"rules\": [{\"host\": \"shop.localhost\", \"http\": $backend}]}") ||
  { echo "error: the cluster refused a project's own domain: $out" >&2; exit 1; }
# Served by an HTTPRoute instead of an Ingress, Zeabur keeps its domain too.
if kubectl get crd httproutes.gateway.networking.k8s.io >/dev/null 2>&1; then
  helm upgrade zeabur "$root/deploy/chart/zeabur" -n "$namespace" --reuse-values --wait --timeout=180s \
    --set ingress.enabled=false --set httpRoute.enabled=true \
    --set-json 'httpRoute.parentRefs=[{"name": "zeabur-e2e", "namespace": "kube-system"}]' >/dev/null
  kubectl -n "$namespace" get httproute/zeabur >/dev/null
  [[ -z "$(kubectl -n "$namespace" get ingress -o name)" ]] ||
    { echo "error: an Ingress is left in $namespace in HTTPRoute mode" >&2; exit 1; }
  for case in "Ingress|{\"rules\": [{\"host\": \"zeabur.localhost\", \"http\": $backend}]}" \
    "HTTPRoute|{\"hostnames\": [\"zeabur.localhost\"], \"rules\": [{}]}"; do
    # A new policy takes a moment to reach the API server's admission.
    for _ in $(seq 1 30); do
      out=$(admit "${case%%|*}" "${case#*|}") || break
      sleep 1
    done
    [[ "$out" == *zeabur-system-hosts-httproutes* ]] ||
      { echo "error: HTTPRoute mode: ${case#*|} in $project: $out" >&2; exit 1; }
  done
  helm rollback zeabur -n "$namespace" --wait --timeout=180s >/dev/null
  echo "domains: Zeabur keeps its domain behind an HTTPRoute"
fi
echo "domains: the system namespaces keep theirs"

# --- Memory when idle -----------------------------------------------------------------------------
# Of the `ci` build (scripts/build-image.sh); release-smoke.sh records the release build's.
anonymous=$(idle_memory "$namespace")
printf '{"pod_anonymous_bytes": %s}\n' "$anonymous" >"$state/measurements.json"
if ((anonymous > memory_budget)); then
  echo "error: idle anonymous memory $anonymous bytes exceeds 30 MiB in every reading" >&2
  exit 1
fi

# --- Removal leaves the cluster as it was -----------------------------------------------------------
[[ -z "${ZEABUR_E2E_KEEP:-}" ]] || exit 0
# As docs/leave/uninstall.mdx removes a chart install.
wait_for "$namespace" helm uninstall zeabur -n "$namespace" --wait --timeout=180s
wait_for "$namespace" kubectl delete namespace "$namespace" --wait --timeout=180s
wait_for zeabur-terminals kubectl wait --for=delete namespace/zeabur-terminals --timeout=180s
wait_for zeabur-api-tokens kubectl wait --for=delete namespace/zeabur-api-tokens --timeout=180s
kubectl delete rolebindings,clusterrolebindings -A -l app.kubernetes.io/managed-by=zeabur,zeabur.com/member --timeout=60s
# The chart keeps the S3 destinations' namespace on purpose; the project's name is the person's.
wait_for zeabur-s3-destinations kubectl delete namespace zeabur-s3-destinations --wait --timeout=180s
kubectl annotate namespace "$project" zeabur.com/display-name-
# Zeabur Builder keeps a buildkitd, with its cache volume, for every namespace that built something.
# The project stays, so its builds' daemon goes here (full profile only).
if kubectl get namespace builder-system >/dev/null 2>&1; then
  wait_for builder-system kubectl -n builder-system delete statefulset "buildkitd-$project" --ignore-not-found --wait --timeout=180s
  # e2e/full/ai-builder.spec.ts leaves its stand-in model and the builder that asks it.
  kubectl delete clusterbuilder agent --ignore-not-found --timeout=60s
  wait_for model-test kubectl delete namespace model-test --ignore-not-found --wait --timeout=180s
fi
# A volume's PersistentVolume goes after its claim, when the provisioner has cleaned the disk.
for _ in $(seq 36); do
  "$root/scripts/dev-cluster.sh" snapshot >"$state/after.txt"
  diff -q "$state/before.txt" "$state/after.txt" >/dev/null && break
  sleep 5
done
if ! diff -u "$state/before.txt" "$state/after.txt"; then
  kubectl get persistentvolumes -o custom-columns='PV:.metadata.name,CLAIM:.spec.claimRef.name,NAMESPACE:.spec.claimRef.namespace,CLASS:.spec.storageClassName,RECLAIM:.spec.persistentVolumeReclaimPolicy,PHASE:.status.phase' >&2 || true
  echo "error: the cluster differs from before the installation (above)" >&2
  exit 1
fi
echo "removal: the cluster is as it was"
