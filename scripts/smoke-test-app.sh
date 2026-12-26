#!/usr/bin/env bash
# Opens the installed desktop app the way a person would, with throwaway data.
# Usage: scripts/smoke-test-app.sh <version> <folder with the app's programs> <screenshot>
# Set USE_KEYCHAIN=1 to keep the key in the real OS keychain.
set -euo pipefail

version=$1 folder=$2 screenshot=$3
work=$(mktemp -d)
export PORTABLE_HOME=$work/data
if [ -z "${USE_KEYCHAIN:-}" ]; then
  echo "smoke test" > "$work/passphrase"
  export PORTABLE_PASSPHRASE_FILE=$work/passphrase
fi
portable() { "$folder/portable" "$@"; }
fail() { echo "FAILED: $1" >&2; exit 1; }

"$folder/portable-desktop" &
app=$!
cleanup() {
  kill $app 2>/dev/null || true
  wait $app 2>/dev/null || true
  portable uninstall || true
  rm -rf "$work" || true
}
trap cleanup EXIT

for _ in $(seq 80); do
  status=$(portable status 2>/dev/null) && break
  kill -0 $app 2>/dev/null || fail "the app closed"
  sleep 0.5
done
echo "${status:-}"
grep -q "Portable $version is running" <<< "${status:-}" || fail "the app did not start the service"
grep -q "Starts at login: yes" <<< "$status" || fail "the service was not installed"
portable memory create --title "Pineapple" --summary "Shown in the screenshot" --body b >/dev/null
sleep 12
kill -0 $app 2>/dev/null || fail "the app closed after starting"

case $(uname) in
  Darwin) screencapture -x "$screenshot" ;;
  Linux) import -window root "$screenshot" ;;
  *) powershell -NoProfile -Command "
      Add-Type -AssemblyName System.Windows.Forms, System.Drawing
      \$area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
      \$image = New-Object System.Drawing.Bitmap \$area.Width, \$area.Height
      [System.Drawing.Graphics]::FromImage(\$image).CopyFromScreen(\$area.Location, [System.Drawing.Point]::Empty, \$area.Size)
      \$image.Save('$screenshot')" ;;
esac
echo "OK: $folder"
