---
name: zeabur-ci
description: Investigate a failed or flaky CI or release run of Zeabur (GitHub Actions or scripts/ci-local.sh) — read the job's log, find the cause, reproduce it on a machine sized like the runner, and fix the test or the code rather than retrying. Use when a check on a pull request or on main fails, or a test passes and fails without a change.
metadata:
  internal: true
---

# When CI fails

Read the job's log, find the cause, reproduce it on a machine sized like the runner, and fix the
test or the code rather than retrying.

## Jobs

The jobs of `.github/workflows/ci.yml` and `.github/workflows/nightly.yml`, each `nix develop -c scripts/ci/<job>.sh`: `lint`
(format, clippy, docs, cargo-deny, unsafe-report, levels, chart in a row), `test`, `ui` and
`demo` on every pull request; `no-ui`, `wording`, `cluster` (cluster tests, `zeaburctl doctor`),
`cluster-ui` (browser tests in local mode on a cluster) and `e2e` (Zeabur and Zeabur Identity in a cluster,
`scripts/e2e.sh`) only in the merge queue, nightly and by hand; `canary` (project history
with VictoriaLogs, VictoriaMetrics and Prometheus, `scripts/e2e-history.sh`) and `e2e-full` (`scripts/e2e.sh` on the full profile) only
nightly and by hand, where a failure opens or updates the issue "Nightly <job> failing"
(`scripts/nightly-issues.sh`); the cluster jobs run on `scripts/dev-cluster.sh`. What each cluster job runs is in
`zeabur-cluster-tests`.

`.github/workflows/release.yml` runs on a `vX.Y.Z` or `vX.Y.Z-<pre-release>` tag, and rehearses
without publishing when run by hand. Its jobs are `prepare` (SemVer, changelog, on `main`, the catalog pin,
`web/dist`), one build job per product: `zeabur-build` (Linux amd64/arm64,
`scripts/release-build-zeabur.sh`), `zeaburctl-build` (Linux amd64/arm64, macOS arm64, Windows
amd64: `scripts/release-build-zeaburctl.sh`, which runs `scripts/release-sign.sh` on macOS) and
`desktop-build`, then `smoke` (`scripts/release-smoke.sh` on Linux), `publish`, `attest`, `release` (the draft release,
created with the files `scripts/release-assets.sh` lists) and `verify` (`scripts/release-verify.sh` on the
draft's assets), then `publish-release` after all platforms pass. The steps call
`bun x zeabur-oss-release` (`@zeabur-oss/release`, `package.json`) to push, sign and verify. A failed release run:
[RELEASE-RECOVERY.md](RELEASE-RECOVERY.md).

## Checks on source code

A rule about source code is a linter rule: oxlint (`web/.oxlintrc.json`, local rules in `web/lint/`)
for TypeScript, clippy or `[workspace.lints]` for Rust. It runs in the editor and ignores comments
and strings that are not code, and an exception is a disable comment that gives the reason. Do not
write a `grep` script for it. `grep` is for the output of a tool, such as a rendered chart,
`readelf` output or a release archive.

## Reading a failure

- `dev-cluster up` ends with the profile, the node, the Helm releases and the image of every
  pod with its digest: what the job really ran. It prints them after a failed `up` too.
- `timeout: sending signal TERM` in a cluster job means its script reached the limit in the
  workflow. The command under way ends, and the script's failure context follows.
- A failed browser test prints each test's `error-context.md` (the page as Playwright saw it) and
  `kubectl get pods,events -A` in the step "Browser test failure context"; read that before
  guessing. Playwright's line reporter gives the file and line of the assertion.
- Polling and isolation rules: `docs/internal/testing.md`, "Waiting and isolation". Known timing
  cases are in `zeabur-cluster-tests`.

## Reproducing

```sh
rsync -a --delete --exclude target --exclude node_modules --exclude web/dist ./ host:zeabur/
ssh host 'cd zeabur && nix develop -c scripts/ci/cluster.sh'   # one job
ssh host 'cd zeabur && scripts/ci-local.sh'                # every job, a result line each
```
- `scripts/ci-local.sh [job…]` runs each job in its own copy of the checkout, three at a time
  (`CI_LOCAL_PARALLEL`), the cluster jobs alone at the end; results in
  `target/ci-local/<job>.result`, logs next to them, a failed job's copy kept under `work/`. Its
  header documents the settings.
- It refuses to start with less than 25 GB free (`CI_LOCAL_MIN_FREE_GB`).
- The cluster jobs download the Zeabur Identity release of the chart's `identity` dependency from
  GitHub, and the node pulls its image from ghcr.io. Set `ZEABUR_IDENTITY_SRC` to a checkout synced
  along to build it instead.

## Fixing

Run what the change touches locally (`bun run fmt:check`, `bun run lint`, `shellcheck`,
`cargo nextest run -p …`), then let CI run the rest; see `zeabur-workflow`.
