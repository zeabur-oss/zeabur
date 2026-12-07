#!/usr/bin/env bash
# Browser tests of the demo server loaded with the scenes (fixtures/scenes/), web/e2e/demo. Run
# inside `nix develop` after scripts/build-ui.sh.
#   scripts/e2e-demo.sh [playwright arguments]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
profile="${CARGO_PROFILE:-dev}"
ZEABUR_UI_DIST="$root/web/dist" cargo build --profile "$profile" --locked -p zeabur-api --example demo
target="${CARGO_TARGET_DIR:-$root/target}/$profile"
[[ "$profile" == dev ]] && target="${CARGO_TARGET_DIR:-$root/target}/debug"

out="$(mktemp -d)"
ZEABUR_DEMO_SCENES=crashloop ZEABUR_DEMO_NOW="${ZEABUR_DEMO_NOW:-2026-10-26T09:00:00Z}" \
  ZEABUR_DEMO_ADDR=127.0.0.1:0 "$target/examples/demo" >"$out/stdout" 2>"$out/stderr" &
demo=$!
trap 'kill "$demo" 2>/dev/null || true; rm -rf "$out"' EXIT
# The demo prints the address it listens on as its first line.
for _ in $(seq 600); do
  [[ -s "$out/stdout" ]] && break
  kill -0 "$demo" 2>/dev/null || break
  sleep 0.1
done
line="$(head -n 1 "$out/stdout")"
if [[ "$line" != "listening on "* ]]; then
  echo "error: the demo server did not start: $line" >&2
  cat "$out/stderr" >&2
  exit 1
fi

cd "$root/web"
ZEABUR_E2E_URL="${line#listening on }" bunx playwright test -c playwright.demo.config.ts "$@"
