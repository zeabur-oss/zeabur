#!/usr/bin/env bash
# Official cargo-tauri archives. Update these pins with cargo-tauri in flake.nix.
set -euo pipefail

case "$TAURI_CLI/$OS-$ARCH" in
  2.12.6/darwin-arm64)
    asset=cargo-tauri-aarch64-apple-darwin.zip
    sha=1c71c48a9aea9616a857c92bab63bc9bce113e348929493ba0bbaa4d3f4ce4c3
    ;;
  2.12.6/windows-amd64)
    asset=cargo-tauri-x86_64-pc-windows-msvc.zip
    sha=39636fa68bc00f13dd610fb57688f292e93742978cc35395f2f1be7c540b88a1
    ;;
  2.12.6/linux-amd64)
    asset=cargo-tauri-x86_64-unknown-linux-gnu.tgz
    sha=057983293b14d88b29331f96b2e57ce9780f887e7a0b76e255844924f83118dc
    ;;
  2.12.6/linux-arm64)
    asset=cargo-tauri-aarch64-unknown-linux-gnu.tgz
    sha=1961bbe130567adce85bf6ff070a5839efe184f3fce74b95a653b0663c335315
    ;;
  *)
    echo "No cargo-tauri digest for $TAURI_CLI on $OS-$ARCH" >&2
    exit 1
    ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
curl --fail --silent --show-error --location --retry 3 --proto '=https' \
  "https://github.com/tauri-apps/tauri/releases/download/tauri-cli-v$TAURI_CLI/$asset" -o "$asset"
actual=$(openssl dgst -sha256 -r "$asset")
if [[ ${actual%% *} != "$sha" ]]; then
  echo "SHA256 mismatch for $asset" >&2
  exit 1
fi

binary=cargo-tauri
if [[ $OS == windows ]]; then
  binary=cargo-tauri.exe
fi
case "$asset" in
  *.zip) unzip -q "$asset" ;;
  *.tgz) tar -xzf "$asset" ;;
esac
bin="${CARGO_HOME:-$HOME/.cargo}/bin"
mkdir -p "$bin"
install -m 755 "$(find . -type f -name "$binary" -print)" "$bin/$binary"
[[ $(cargo tauri --version) == "tauri-cli $TAURI_CLI" ]]
