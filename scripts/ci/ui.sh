#!/usr/bin/env bash
# The web interface: lint (the banned styles and copy patterns are oxlint rules), unused code and
# layer boundaries, new findings in the changed files, build, unit tests, generated API types up to date, the screenshot specs
# type-checked, no use of a deprecated declaration, size budget, a build that embeds it, and the
# browser tests of the demo server on the scenes. The health and duplication report after it does
# not fail the job.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/lib.sh

./scripts/build-ui.sh
(
  cd web
  bun run lint
  bun run fallow dead-code --baseline fallow-baseline.json
  # On a pull request, HEAD is GitHub's merge commit and HEAD^ is the base branch.
  bun run fallow audit --base "${FALLOW_AUDIT_BASE:-HEAD^}"
  bun run test
  bun run gen:api
)
git diff --exit-code -- web/src/api/zeabur.ts web/src/api/rules.ts
(cd scripts/shots; bun run typecheck)
(cd web; bun scripts/check-deprecated.ts .)
./scripts/ui-budget.sh
ZEABUR_UI_DIST="$PWD/web/dist" cargo build --profile ci --locked -p zeabur -p zeaburctl
ZEABUR_UI_DIST="$PWD/web/dist" cargo nextest run --cargo-profile ci --locked -p zeabur-ui --features interface
CARGO_PROFILE=ci ./scripts/e2e-demo.sh
(cd web; bun run fallow dupes --summary)
