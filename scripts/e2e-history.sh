#!/usr/bin/env bash
# Run on the disposable cluster that scripts/ci/canary.sh prepares.
set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/lib.sh

machine=$(uname -m)
[[ $machine != arm64 ]] || machine=aarch64
target="$machine-unknown-linux-musl"
ZEABUR_UI_DIST="$PWD/web/dist" cargo build --locked --profile ci --target "$target" -p zeabur-api --example history-reader
export ZEABUR_HISTORY_READER="$PWD/target/$target/ci/examples/history-reader"
cargo -q run --locked -p xtask -- e2e-history
