#!/usr/bin/env bash
# Browser tests of the demo server loaded with the scenes (fixtures/scenes/), web/e2e/demo. Run
# inside `nix develop` after scripts/build-ui.sh.
#   scripts/e2e-demo.sh [playwright arguments]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
ZEABUR_UI_DIST="$root/web/dist" cargo build --locked -p zeabur-api --example demo

export ZEABUR_DEMO_SCENES=crashloop ZEABUR_DEMO_NOW="${ZEABUR_DEMO_NOW:-2026-10-26T09:00:00Z}"
# Cargo reads a relative CARGO_TARGET_DIR from here, not from web/.
ZEABUR_E2E_DEMO="$(realpath "${CARGO_TARGET_DIR:-$root/target}")/debug/examples/demo"
export ZEABUR_E2E_DEMO
cd "$root/web"
bunx playwright test -c playwright.demo.config.ts "$@"
