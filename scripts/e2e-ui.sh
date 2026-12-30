#!/usr/bin/env bash
# Browser tests of the web interface in local mode: the dev build of `zeaburctl ui`, with the
# interface embedded, against the current kubeconfig context (a disposable cluster), driven by
# Playwright. Run inside `nix develop` on Linux after scripts/build-ui.sh.
#   scripts/e2e-ui.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
namespace=zeabur-e2e
out="$root/target/e2e-ui"
mkdir -p "$out"
source "$root/scripts/wait.sh"

# The write tests start from the manifest as applied: what an earlier run added (a variable, a
# volume, a policy) goes with the namespace.
wait_for "$namespace" kubectl delete namespace "$namespace" "$namespace-adopt" "$namespace-files" \
  "$namespace-crowded" --ignore-not-found --wait --timeout=180s
kubectl apply -f "$root/web/e2e/manifests/talker.yaml" \
  -f "$root/web/e2e/manifests/second-project.yaml" \
  -f "$root/web/e2e/manifests/files.yaml" >/dev/null
wait_for "$namespace" kubectl -n "$namespace" rollout status deployment/talker --timeout=180s
wait_for "$namespace" kubectl -n "$namespace" rollout status deployment/editor --timeout=180s
wait_for "$namespace-files" kubectl -n "$namespace-files" rollout status deployment/keeper --timeout=180s
wait_for "$namespace-files" kubectl -n "$namespace-files" rollout status deployment/distroless --timeout=180s
wait_for "$namespace-files" kubectl -n "$namespace-files" rollout status deployment/noshell --timeout=180s
# A project of 40 services for the layout test, each a pause container.
{
  printf 'apiVersion: v1\nkind: Namespace\nmetadata:\n  name: %s-crowded\n  labels:\n    zeabur.com/project: "true"\n' "$namespace"
  for i in $(seq -w 1 40); do
    printf -- '---\napiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: service-%s\n  namespace: %s-crowded\n' "$i" "$namespace"
    printf 'spec:\n  replicas: 1\n  selector:\n    matchLabels:\n      app: service-%s\n  template:\n    metadata:\n      labels:\n        app: service-%s\n' "$i" "$i"
    printf '    spec:\n      containers:\n        - name: pause\n          image: registry.k8s.io/pause:3.10\n'
  done
} | kubectl apply -f - >/dev/null
wait_for "$namespace-crowded" kubectl -n "$namespace-crowded" wait --for=condition=available deployment --all --timeout=300s
pod=$(kubectl -n "$namespace" get pods -l app=talker -o jsonpath='{.items[0].metadata.name}')
# The crashing Deployment must have crashed a few times before the Overview test looks for it.
# Between restarts the kubelet reports the container as `waiting: CrashLoopBackOff`,
# `terminated: Error`, or, for a moment after each restart, `running` (observed on k3s v1.36.5),
# so wait on the restart count, not the reason.
restarts=0
for _ in $(seq 1 90); do
  restarts=$(kubectl --request-timeout=20s -n "$namespace" get pods -l app=crasher \
    -o jsonpath='{.items[0].status.containerStatuses[0].restartCount}' 2>/dev/null || true)
  if [[ "${restarts:-0}" -ge 2 ]]; then break; fi
  sleep 2
done
if [[ "${restarts:-0}" -lt 2 ]]; then
  echo "error: deployment/crasher has not restarted twice (restarts: ${restarts:-0})" >&2
  diagnose "$namespace"
  exit 1
fi

ZEABUR_UI_DIST="$root/web/dist" cargo build --locked -p zeaburctl
"$root/target/debug/zeaburctl" ui --no-browser >"$out/zeaburctl.log" 2>&1 &
server=$!
trap 'kill "$server" 2>/dev/null || true' EXIT
url=""
for _ in $(seq 1 100); do
  url=$(rg -o 'http://127\.0\.0\.1:[0-9]+/\?zeabur-launch=[0-9a-f]+' "$out/zeaburctl.log" || true)
  [[ -n "$url" ]] && break
  sleep 0.2
done
if [[ -z "$url" ]]; then
  echo "error: zeaburctl ui printed no link:" >&2
  cat "$out/zeaburctl.log" >&2
  exit 1
fi

cd "$root/web"
ZEABUR_E2E_URL="$url" ZEABUR_E2E_NAMESPACE="$namespace" ZEABUR_E2E_POD="$pod" \
  ZEABUR_E2E_ADOPT="$namespace-adopt" ZEABUR_E2E_CROWDED="$namespace-crowded" \
  ZEABUR_E2E_UNCHECKED=Deployment/talker ZEABUR_E2E_NO_SHELL="$namespace-files/noshell" \
  bun run e2e --reporter=line --output="$out/results"
