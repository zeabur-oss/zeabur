#!/usr/bin/env bash
# The browser tests of the demo server on the scenes (web/e2e/demo).
set -euo pipefail
cd "$(dirname "$0")/../.."

./scripts/build-ui.sh
./scripts/e2e-demo.sh "$@"
