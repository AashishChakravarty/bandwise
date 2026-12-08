#!/bin/sh
# Renders every screen of the interface and the menu bar popover to PNG files from the sample data,
# for checking the look without the app: wide (1200x900, or SNAPSHOT_WIDE=<width>,<height>) and phone
# (390x844), light and dark, plus the wide layout as Windows shows it.
# Usage: scripts/snapshot.sh <output-directory>
set -eu

[ $# -eq 1 ] || { echo "Usage: $0 <output-directory>" >&2; exit 2; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."

chrome="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
[ -x "$chrome" ] || { echo "Google Chrome is not installed at $chrome" >&2; exit 1; }
port=${SNAPSHOT_PORT:-14207}
work=$(mktemp -d)
server=
cleanup() {
  [ -z "$server" ] || kill "$server" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT INT TERM

# Any mode but "production" keeps the sample data in the build.
npx vite build --mode snapshot --outDir "$work/site" --emptyOutDir --logLevel warn

python3 -m http.server "$port" --bind 127.0.0.1 --directory "$work/site" >/dev/null 2>&1 &
server=$!
tries=0
until curl -fs "http://127.0.0.1:$port/" >/dev/null; do
  tries=$((tries + 1))
  if [ "$tries" -gt 50 ] || ! kill -0 "$server" 2>/dev/null; then
    echo "The local server did not start on port $port" >&2
    exit 1
  fi
  sleep 0.1
done

# The sample data has no app to ask for pictures, so the SF Symbols and app icons it shows are drawn here.
symbols=$(grep -oh 'data-symbol="[^"]*"' index.html | cut -d'"' -f2 | sort -u | sed 's/^/symbol:/')
swift scripts/make-pictures.swift "$work/site/pictures.json" $symbols \
  symbol:terminal symbol:chevron.down symbol:chevron.up.chevron.down symbol:exclamationmark.triangle.fill \
  symbol:equal.circle symbol:arrow.up.circle symbol:clock symbol:calendar \
  symbol:wifi.router symbol:tv symbol:iphone symbol:ipad symbol:laptopcomputer symbol:questionmark.circle \
  "app:Google Chrome=/Applications/Google Chrome.app" "app:Safari=/Applications/Safari.app" \
  "app:Music=/System/Applications/Music.app" "app:Mail=/System/Applications/Mail.app" \
  "app:Slack=/Applications/Slack.app"

# Chrome's window is never narrower than 500 px, so each screen is shown in a frame of the wanted size
# at the window's top left and the screenshot is cut to that size.
# The frame does not scroll: headless Chrome leaves the fixed tab bar out of a frame that can.
# shoot <file name> <width,height> <address after "/?mock=1">
shoot() {
  width=${2%,*}
  cat >"$work/site/frame.html" <<HTML
<!doctype html>
<style>html, body { margin: 0; overflow: hidden } iframe { display: block; border: 0 }</style>
<iframe width="$width" height="${2#*,}" scrolling="no" src="/?mock=1$3"></iframe>
HTML
  for theme in light dark; do
    # Blink's preferredColorScheme: 0 is dark, 1 is light.
    scheme=$([ "$theme" = dark ] && echo 0 || echo 1)
    "$chrome" --headless=new --disable-gpu --hide-scrollbars --no-first-run \
      --user-data-dir="$work/chrome" --window-size="$2" --timeout=3000 \
      --blink-settings=preferredColorScheme="$scheme" \
      --screenshot="$out/$1-$width-$theme.png" \
      "http://127.0.0.1:$port/frame.html?$1-$width" >/dev/null 2>&1
  done
}

# An entry is a screen's address, optionally followed by a sample-data switch such as "&blocked=1".
for entry in overview apps apps/Dropbox activity devices "devices&blocked=1" speedtest "speedtest&tests=1" settings; do
  screen=${entry%%&*}
  switch=${entry#"$screen"}
  name=$(echo "$entry" | sed 's|apps/.*|app-detail|; s|&\(.*\)=1|-\1|')
  for size in ${SNAPSHOT_WIDE:-1200,900} 390,844; do
    shoot "$name" "$size" "$switch#$screen"
  done
done
# The wide layout as a Windows PC shows it: look-alike icons and no Mac-only features.
for screen in overview apps apps/Dropbox activity settings; do
  name=$(echo "$screen" | sed 's|apps/.*|app-detail|')
  shoot "$name-windows" "${SNAPSHOT_WIDE:-1200,900}" "&windows=1#$screen"
done
# The menu bar popover, in a frame the size of its window.
shoot popover 408,781 "&popover=1"
shoot popover-costly 408,945 "&popover=1&costly=1"
ls "$out"
