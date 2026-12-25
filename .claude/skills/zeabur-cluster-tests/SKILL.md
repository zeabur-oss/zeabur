---
name: zeabur-cluster-tests
description: Run Zeabur's Kubernetes integration and end-to-end tests on a disposable k3s cluster. Use when changing zeabur-kube, anything that reads or writes cluster objects, the server, its manifests or the container image.
metadata:
  internal: true
---

# Cluster tests

Run cluster tests on a disposable Linux machine or VM, never on the cluster you use. Sync with `rsync -a --delete --exclude target --exclude
node_modules --exclude web/dist ./ host:zeabur/`.

## Cluster
```sh
nix run .#dev-cluster -- up [--profile bare|full] [--identity-src ../identity]
export KUBECONFIG=$PWD/target/dev-cluster/kubeconfig   # never your normal context
nix run .#dev-cluster -- down
```
`scripts/dev-cluster.sh` (`cargo xtask dev-cluster`, `xtask/src/dev_cluster.rs`) is the one
cluster setup: the `cluster`, `cluster-ui` and `e2e` jobs,
`cargo xtask e2e` and `release-smoke.sh` all use it. It installs Zeabur Identity (the signed
release of the chart's `identity` dependency, or built from `--identity-src`) and Zeabur
from its chart with `helm upgrade --install` (values in `xtask/src/dev_cluster/zeabur.rs`;
`proxy.enabled` when Zeabur Proxy's image is built), and imports busybox for the exec test. `--profile full` adds cert-manager,
CloudNativePG with Barman Cloud, Percona MongoDB, Keel and zot (each with the Helm commands Zeabur
Catalog gives), the test S3, and Zeabur Builder's chart from `xtask/pins/zeabur-builder`, pushing
anonymously to zot. The node pulls `zot.zot.svc:5000` through a mirror to
zot's fixed ClusterIP 10.43.0.50, checked against zot's CA.
`--profile bare` is the cluster alone: run `binary(kubernetes)` and `e2e-ui.sh` there (the
`cluster` and `cluster-ui` jobs do), since Zeabur's ValidatingAdmissionPolicy `zeabur-project-namespace` stops
their non-admin people from changing namespace labels. To run a whole
job as CI does, use `scripts/ci-local.sh cluster` (see `zeabur-ci`).

## Run
```sh
cargo nextest run --locked --run-ignored only -E 'binary(kubernetes)'   # every crate's tests/kubernetes.rs
./scripts/build-ui.sh && ./scripts/e2e-ui.sh                             # browser tests, local mode
./scripts/e2e-browser.sh           # web/e2e/full, Zeabur in the cluster
cargo xtask e2e                    # up, web/e2e/full, the installed tests, memory, removal, down
```
- `e2e-ui.sh` recreates the namespace `zeabur-e2e` from `web/e2e/manifests/talker.yaml` (a
  healthy service, a ConfigMap reader, and `crasher`, which exits 1 at once), waits until
  `crasher` has restarted twice, starts the release `zeaburctl ui`, and runs `web/e2e` with
  Playwright. Failures land in `target/e2e-ui/results/<test>/` (`error-context.md`, a trace).
- `cargo xtask e2e [up options]` (`xtask/src/e2e.rs`) brings the cluster up, runs `web/e2e/full`,
  the tests from outside (`xtask/src/e2e/installed`), the memory and the removal check, and
  deletes the cluster (`ZEABUR_E2E_KEEP=1` keeps it and skips the removal check). An interrupted
  run leaves the cluster: `cargo xtask dev-cluster down`.
- `cargo nextest run -p xtask --run-ignored only -E 'test(/^e2e::installed::/)'` runs only the
  tests from outside on a cluster of `up`; those under `builds::` need `--profile full`. Each has
  a project of its own (`Project`) and, for automation, an API token (`ApiToken`).
- `e2e-browser.sh [playwright args]` runs only `web/e2e/full` on the cluster. It deletes the e2e
  users and their `zeabur.com/member` bindings and makes them again first, so every user comes
  from today's code; never reuse a user from an earlier run. On the full profile a spec that
  would skip for a missing component fails instead.
- `e2e/full/git-private.spec.ts` deploys a private GitHub repository with a deploy key and runs
  only with `E2E_PRIVATE_GIT_REPO` set (e.g. `git@github.com:zeabur-oss/oss-private-git-demo.git`).
  With `E2E_GH_DEPLOY_KEY=1` it adds the key read-only and removes it with `gh repo deploy-key`
  (gh signed in with admin on that repository); otherwise it prints `E2E_DEPLOY_KEY_ADD …` and
  `E2E_DEPLOY_KEY_REMOVE …` lines and waits for someone to do each.

## Writing one
- Start from `zeabur_test_support::sandbox::Sandbox::new(prefix, rules)` (dev-dependency with the
  `sandbox` feature). It prepares the namespace, the person's service account, Role, RoleBinding
  and token. Assert through `user()` and `user_api()`, never through `admin_api()`.
- Dropping the sandbox deletes its namespace, and the cluster-scoped roles named with
  `delete_cluster_role`, even when the test fails.

## What the kubelet reports for a crash-looping container
Observed on k3s v1.36.5 with a container that exits at once; tests about a failing pod must hold
in every one of these states, not only the first:
- **After the first restart**: `state.waiting.reason: CrashLoopBackOff`; the previous run's log
  (`previous=true`) is readable.
- **From the second restart on**, for most of each back-off: `state.terminated.reason: Error`,
  and `lastState` names the run before, which the kubelet has already removed: `previous=true`
  answers `unable to retrieve container logs for containerd://…` (with status 200; Zeabur reports
  it as a `log-unavailable` problem). The current log (`previous=false`) holds the crashed run's
  output.
- **For a moment after each restart**: `state.running`, with the last exit in `lastState`; the
  interface shows "Running, n restarts, last exit 1".

Wait on `restartCount` (as `e2e-ui.sh` does), and read both logs until one has the line.

## What to check when something fails
- **The exec test times out**: busybox was not imported; `kubectl describe pod shell -n <ns>`.
- **It fails on GitHub but not here**: `zeabur-ci`.

Clean up with `nix run .#dev-cluster -- down`.
