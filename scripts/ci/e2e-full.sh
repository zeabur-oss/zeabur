#!/usr/bin/env bash
# scripts/ci/e2e.sh on the full profile, which adds Zeabur Builder and the operators of PostgreSQL,
# MongoDB, MySQL and MariaDB: the browser specs that deploy from Git, from an uploaded folder and a database run here
# and skip in `e2e`.
set -euo pipefail
# Keep the cluster components in sync with the pinned Builder used by this checkout.
export ZEABUR_CATALOG_URL="${ZEABUR_CATALOG_URL:-file://${ZEABUR_CATALOG_API}/}"
exec "$(dirname "$0")/e2e.sh" --profile full
