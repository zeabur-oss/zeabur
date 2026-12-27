#!/usr/bin/env bash
# On Linux, a second launch of the desktop app ends, and the running app shows its chooser.
# usage: scripts/ci/desktop-launch.sh <program>, on a session bus and a display of its own
set -euo pipefail
app=$1
HOME=$(mktemp -d)
export HOME XDG_CONFIG_HOME="$HOME/config" XDG_DATA_HOME="$HOME/data" XDG_CACHE_HOME="$HOME/cache"
export DO_NOT_TRACK=1 GDK_BACKEND=x11

set -m
"$app" &
first=$!
set +m
# WebKit's own processes outlive the app for a moment and still write to its cache.
stop() {
  kill -- -"$first" 2>/dev/null || true
  for _ in {1..300}; do
    kill -0 -- -"$first" 2>/dev/null || break
    sleep 0.1
  done
  rm -rf "$HOME"
}
trap stop EXIT

chooser() {
  timeout 60 xdotool search --sync --onlyvisible --name '^Zeabur$' | head -n 1
}
window=$(chooser)
# Hide it, so that only the second launch can bring it back.
xdotool windowunmap --sync "$window"

timeout 60 "$app"
if [[ $(chooser) != "$window" ]]; then
  echo "The second launch opened a window of its own." >&2
  exit 1
fi
kill -0 "$first"
echo "A second launch shows the chooser of the running app."
