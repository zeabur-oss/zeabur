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
    (.checks | map(.name)) == ["cluster-version", "components", "cluster-gaps", "setup-rights", "project-rules",
      "zeabur-identity-installed", "zeabur-identity-client", "zeabur-identity-user", "zeabur-identity-issuer-trust"]
    and all(.checks[]; (.status | IN("ok", "warning", "critical", "skipped", "error"))
      and (.findings | type == "array") and (.fix == null or (.fix | type == "string")))
    and status("setup-rights") == "ok"
    and status("project-rules") == "skipped"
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
cargo nextest run --locked --run-ignored only -E 'binary(kubernetes)'
check_doctor
