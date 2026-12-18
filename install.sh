#!/bin/sh
# Installs the latest Bandwise release on a Mac:
#   curl -fsSL https://raw.githubusercontent.com/AashishChakravarty/bandwise/main/install.sh | sh
# It puts Bandwise.app in /Applications, or in ~/Applications when that folder needs an administrator,
# and never uses sudo. BANDWISE_DIR=<folder> installs it somewhere else.
set -eu

REPO=AashishChakravarty/bandwise

fail() {
  echo "Bandwise install: $1" >&2
  exit 1
}

# Everything runs from a function, so a download that stops halfway runs nothing.
main() {
  [ "$(uname -s)" = Darwin ] ||
    fail "this installer is for macOS. For Windows see https://github.com/$REPO/releases/latest"

  latest=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest") ||
    fail "could not reach GitHub"
  version=${latest##*/v}
  case $version in
    "" | *[!0-9.]*) fail "could not find the latest version" ;;
  esac

  dir=${BANDWISE_DIR:-/Applications}
  if [ -z "${BANDWISE_DIR:-}" ] && [ ! -w "$dir" ]; then
    dir="$HOME/Applications"
  fi
  mkdir -p "$dir"

  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT

  echo "Downloading Bandwise $version..."
  curl -fsSL -o "$tmp/app.tar.gz" \
    "https://github.com/$REPO/releases/download/v$version/Bandwise_${version}_universal.app.tar.gz" ||
    fail "could not download version $version"
  tar -xzf "$tmp/app.tar.gz" -C "$tmp"
  [ -x "$tmp/Bandwise.app/Contents/MacOS/bandwise" ] || fail "the download is not the Bandwise app"

  rm -rf "$dir/Bandwise.app"
  mv "$tmp/Bandwise.app" "$dir/"
  echo "Installed Bandwise $version in $dir."

  if pgrep -xq bandwise; then
    echo "Bandwise is running: quit it and open it again to use this version."
  else
    open "$dir/Bandwise.app"
  fi
}

main
