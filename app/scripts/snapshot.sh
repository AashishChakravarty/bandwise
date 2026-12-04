#!/bin/sh
# Renders every screen of the interface to PNG files from the sample data, for checking the look
# without the app: wide (1200x900) and phone (390x844), light and dark.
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

# Chrome's window is never narrower than 500 px, so each screen is shown in a frame of the wanted size
# at the window's top left and the screenshot is cut to that size.
# The frame does not scroll: headless Chrome leaves the fixed tab bar out of a frame that can.
# An entry is a screen's address, optionally followed by a sample-data switch such as "&costly=1".
for entry in overview "overview&costly=1" apps apps/Dropbox activity devices "devices&blocked=1" speedtest \
  "speedtest&tests=1" settings; do
  screen=${entry%%&*}
  switch=${entry#"$screen"}
  name=$(echo "$entry" | sed 's|apps/.*|app-detail|; s|&\(.*\)=1|-\1|')
  for size in 1200,900 390,844; do
    width=${size%,*}
    cat >"$work/site/frame.html" <<HTML
<!doctype html>
<style>html, body { margin: 0; overflow: hidden } iframe { display: block; border: 0 }</style>
<iframe width="$width" height="${size#*,}" scrolling="no" src="/?mock=1$switch#$screen"></iframe>
HTML
    for theme in light dark; do
      # Blink's preferredColorScheme: 0 is dark, 1 is light.
      scheme=$([ "$theme" = dark ] && echo 0 || echo 1)
      "$chrome" --headless=new --disable-gpu --hide-scrollbars --no-first-run \
        --user-data-dir="$work/chrome" --window-size="$size" --timeout=3000 \
        --blink-settings=preferredColorScheme="$scheme" \
        --screenshot="$out/$name-$width-$theme.png" \
        "http://127.0.0.1:$port/frame.html?$name-$width" >/dev/null 2>&1
    done
  done
done
ls "$out"
