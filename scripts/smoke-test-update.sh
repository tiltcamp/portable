#!/usr/bin/env bash
# Has the installed desktop app update itself to the packages in a folder, with
# throwaway data. They must carry our real signature. For CI: this changes the
# app's settings and closes every copy of it.
# Usage: scripts/smoke-test-update.sh <folder with the app's programs> <latest.json> <packages>
set -euo pipefail

folder=$1 manifest=$2 packages=$3
port=8765
work=$(mktemp -d)
export PORTABLE_HOME=$work/data
fail() { echo "FAILED: $1" >&2; cat "$work/requests" >&2 || true; exit 1; }

id=com.github.tiltcamp.portable.desktop
case $(uname) in
  Darwin) settings="$HOME/Library/Application Support/$id" program=$folder/portable-desktop ;;
  *) settings=$(cygpath "$APPDATA")/$id program=$folder/portable-desktop.exe ;;
esac
close() {
  case $(uname) in
    Darwin) pkill -x portable-desktop || true ;;
    *) MSYS_NO_PATHCONV=1 taskkill /F /IM portable-desktop.exe > /dev/null 2>&1 || true ;;
  esac
}
running() {
  case $(uname) in
    Darwin) pgrep -x portable-desktop > /dev/null ;;
    *) grep -q portable-desktop <<< "$(MSYS_NO_PATHCONV=1 tasklist /FI "IMAGENAME eq portable-desktop.exe")" ;;
  esac
}
python=$(command -v python3 || command -v python)
(cd "$packages" && exec "$python" -m http.server $port --bind 127.0.0.1) > "$work/requests" 2>&1 &
server=$!
cleanup() {
  close
  kill $server 2>/dev/null || true
  "$folder/portable" uninstall || true
  rm -rf "$work" || true
}
trap cleanup EXIT

offer() { # <version>
  jq --arg version "$1" --arg base "http://127.0.0.1:$port/" \
    '.version = $version | .platforms |= map_values(.url |= $base + (split("/") | last))' \
    "$manifest" > "$work/offer.json"
  export PORTABLE_TEST_UPDATE=$work/offer.json
  if command -v cygpath > /dev/null; then PORTABLE_TEST_UPDATE=$(cygpath -w "$PORTABLE_TEST_UPDATE"); fi
}
fetched() { grep -c '"GET .* 200' "$work/requests" || true; }
wait_for() { # <seconds> <what> <command>...
  local deadline=$((SECONDS + $1)) what=$2
  shift 2
  until "$@"; do
    [ $SECONDS -lt $deadline ] || fail "$what"
    sleep 1
  done
}

close
mkdir -p "$settings"
echo '{"daily":true,"automatic":true}' > "$settings/updates.json"
# Updating replaces the program, even with one that has the same contents.
touch -t 202001010000 "$program" "$work/old"
replaced() { [ "$program" -nt "$work/old" ]; }

# The package is genuine, but signed as another version than it is offered as.
offer 99.0.0
"$program" --hidden &
first() { [ "$(fetched)" -ge 1 ]; }
wait_for 90 "never downloaded the mislabeled update" first
sleep 10
if replaced; then fail "installed an update signed as a different version"; fi
running || fail "closed after refusing an update"
close
sleep 2

offer "$(jq -r .version "$manifest")"
"$program" --hidden &
wait_for 120 "did not install the update" replaced
settled() { running && [ ! -e "$settings/updated-quietly" ]; }
wait_for 60 "did not start again after updating" settled
wait_for 60 "the background service is not running" "$folder/portable" status
echo "OK: updated itself"
