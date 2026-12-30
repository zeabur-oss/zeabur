#!/usr/bin/env bash
# Browser tests in local mode with the embedded interface (web/e2e), on the development cluster
# (scripts/dev-cluster.sh, which also reads K3S_IMAGE and ZEABUR_REGISTRY_MIRRORS). The cluster is
# deleted at the end; ZEABUR_CI_KEEP=1 keeps it.
set -euo pipefail
cd "$(dirname "$0")/../.."

# A failed browser test's files stay on the machine (or need a download on GitHub): print what
# explains it into the log, each test's page snapshot and the pods it looked at.
browser_failure_context() {
  local context
  for context in target/e2e-ui/results/*/error-context.md; do
    [[ -f "$context" ]] || continue
    echo "::group::$context"
    cat "$context"
    echo "::endgroup::"
  done
  kubectl get pods,events -A -o wide || true
}

# At the job's limit, `timeout` stops the browser tests; what they left is still printed.
trap : TERM
# Bun's downloads come before the cluster, whose Traefik then holds this machine's port 443.
./scripts/build-ui.sh
if [[ -z "${ZEABUR_CI_KEEP:-}" ]]; then
  trap './scripts/dev-cluster.sh down' EXIT
fi
./scripts/dev-cluster.sh up --profile bare
export KUBECONFIG="$PWD/target/dev-cluster/kubeconfig"
if ! ./scripts/e2e-ui.sh; then
  browser_failure_context
  exit 1
fi
