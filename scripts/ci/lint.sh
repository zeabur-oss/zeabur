#!/usr/bin/env bash
# The short checks: each needs about a minute to set up a runner and its dev shell but much less
# to run. `lint.sh` installs the root packages and runs both groups one after another; CI installs
# them once and runs the groups side by side. The cargo group stays in one process because its
# steps share the target/ lock.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/lib.sh

fmt() {
  cargo fmt --all --check
  nixfmt --check flake.nix
  (cd web; bun run fmt:check)
  (cd scripts/shots; bun run fmt:check)
  bun fmt --check scripts/*.ts
}

static() {
  fmt
  shellcheck scripts/*.sh scripts/ci/*.sh scripts/hooks/*
  ./scripts/ci/patterns.sh
  jactionlint
  bun check scripts/
  bun test scripts/
}

cargo_checks() {
  cargo lint
  RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --document-private-items --locked
  cargo deny --locked check
  # The fuzz crate is its own workspace and only the nightly run builds it, so check its lock here.
  cargo metadata --manifest-path crates/zeabur-proxy/fuzz/Cargo.toml --locked --format-version 1 >/dev/null
  # Writes target/unsafe-report.md, which the workflow uploads.
  node_modules/.bin/zeabur-oss-unsafe-report zeabur zeaburctl zeabur-proxy
  node_modules/.bin/zeabur-oss-levels
  # The Helm chart: lint, what every rendering promises, and the values it refuses.
  ./scripts/check-chart.sh
}

case "${1:-all}" in
  fmt) fmt ;;
  static) static ;;
  cargo) cargo_checks ;;
  all) bun install --frozen-lockfile; static; cargo_checks ;;
  *) echo "usage: lint.sh [fmt|static|cargo]" >&2; exit 2 ;;
esac
