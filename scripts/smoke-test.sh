#!/usr/bin/env bash
# Uses a finished binary the way a person would, with throwaway data.
# Usage: scripts/smoke-test.sh <version> <command that runs portable>
# Set USE_KEYCHAIN=1 to keep the key in the real OS keychain.
set -euo pipefail

version=$1
shift
PORTABLE_HOME=$(mktemp -d)
export PORTABLE_HOME
[ -n "${USE_KEYCHAIN:-}" ] || export PORTABLE_PASSPHRASE="smoke test"
fail() { echo "FAILED: $1" >&2; exit 1; }

[ "$("$@" --version | tr -d '\r')" = "portable $version" ] || fail "wrong version"

"$@" serve --port 0 &
server=$!
cleanup() {
  kill $server 2>/dev/null || true
  wait $server 2>/dev/null || true
  rm -rf "$PORTABLE_HOME" || true
}
trap cleanup EXIT
for _ in $(seq 60); do
  "$@" status >/dev/null 2>&1 && ready=1 && break
  kill -0 $server 2>/dev/null || fail "the server stopped"
  sleep 0.5
done
[ -n "${ready:-}" ] || fail "the server did not start"

"$@" memory create --title Smoke --summary "A test" --body "pineapple on pizza" >/dev/null
grep -q Smoke <<< "$("$@" --json memory search pineapple)" || fail "search missed the memory"
url=$("$@" open --print | tr -d '\r')
grep -q app.js <<< "$(curl -fsS --noproxy '*' "${url%%#*}")" || fail "the web page did not load"
! grep -rqa pineapple "$PORTABLE_HOME" || fail "memory is readable on disk"
echo "OK: $*"
