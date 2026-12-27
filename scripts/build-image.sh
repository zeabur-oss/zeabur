#!/usr/bin/env bash
# Build the development image on Linux inside nix develop.
#   scripts/build-image.sh zeabur:dev
set -euo pipefail

tag="${1:?usage: build-image.sh <tag>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
source "$root/scripts/lib.sh"
machine=$(uname -m)
[[ $machine != arm64 ]] || machine=aarch64
target="$machine-unknown-linux-musl"
context="$root/target/image"
rm -rf "$context"
mkdir -p "$context"

"$root/scripts/build-ui.sh"
ZEABUR_UI_DIST="$root/web/dist" cargo build --profile ci --locked --target "$target" -p zeabur --manifest-path "$root/Cargo.toml"
# Staged with explicit modes, which COPY keeps (no `--chmod`, so the classic builder works
# too): the binary 0555, directories 0755, the CA bundle 0444.
install -m 0555 "$root/target/$target/ci/zeabur" "$context/zeabur"
install -d -m 0755 "$context/etc" "$context/etc/ssl" "$context/etc/ssl/certs"
install -m 0444 "${ZEABUR_CA_BUNDLE:?run inside nix develop}" "$context/etc/ssl/certs/ca-certificates.crt"
docker build --file "$root/Containerfile" --tag "$tag" "$context"
