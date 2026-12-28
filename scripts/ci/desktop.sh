#!/usr/bin/env bash
# The desktop app (desktop/, a Cargo workspace of its own) with the main workspace's rules: the
# rules check, format, lint, tests and cargo-deny for each platform it builds for, and the pages it
# bundles (desktop/web). Runs in `nix develop .#desktop`, which has the GTK and WebKitGTK libraries
# on Linux. `--all-features` embeds desktop/web/dist, so the pages are built first.
set -euo pipefail
cd "$(dirname "$0")/../.."
source scripts/lib.sh
# Under target/, which CI caches.
export CARGO_TARGET_DIR="$PWD/target/desktop"

./scripts/check-desktop.sh
(
  cd desktop/web
  bun ci
  bun run fmt:check
  bun run lint
  bun run test
  rm -rf dist
  bun run build
)
(
  cd desktop
  cargo fmt --all --check
  cargo lint
  cargo nextest run --workspace --all-features --locked --no-tests=warn
)
if [[ $(uname) == Linux ]]; then
  cargo build --manifest-path desktop/Cargo.toml --all-features --locked
  # Nix's D-Bus has its configuration in the store, not in /etc.
  dbus=$(dirname "$(dirname "$(readlink -f "$(command -v dbus-run-session)")")")
  dbus-run-session --config-file="$dbus/share/dbus-1/session.conf" -- \
    xvfb-run -a scripts/ci/desktop-launch.sh "$CARGO_TARGET_DIR/debug/zeabur-desktop"
fi
# deny.toml's targets are the container image's; these are the desktop app's.
for target in aarch64-apple-darwin x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu \
  x86_64-pc-windows-msvc aarch64-pc-windows-msvc; do
  cargo deny --manifest-path desktop/Cargo.toml --config deny.toml --all-features --locked \
    --target "$target" check
done
