#!/bin/sh
# Builds Bandwise.app (menu bar item plus dashboard window) from the Swift package.
# Usage: ./build.sh            build ./Bandwise.app (universal: Apple silicon and Intel)
#        ./build.sh install    build, then replace /Applications/Bandwise.app and open it
#        ./build.sh package    build, then make a zip and a disk image in dist/ for sharing
set -eu
cd "$(dirname "$0")"

version=2.1
arch="--arch arm64 --arch x86_64"
swift build -c release $arch --product Bandwise
bin="$(swift build -c release $arch --show-bin-path)/Bandwise"

app=Bandwise.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/Bandwise"
cp Resources/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>local.bandwise</string>
    <key>CFBundleName</key><string>Bandwise</string>
    <key>CFBundleDisplayName</key><string>Bandwise</string>
    <key>CFBundleExecutable</key><string>Bandwise</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>15.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
    <key>LSUIElement</key><true/>
    <key>NSLocalNetworkUsageDescription</key>
    <string>Bandwise looks for devices on your home network to list them on the Devices page.</string>
</dict>
</plist>
EOF
codesign --force --sign - "$app"
echo "Built $app"

if [ "${1:-}" = "install" ]; then
    osascript -e 'tell application id "local.bandwise" to quit' >/dev/null 2>&1 || true
    sleep 1
    rm -rf /Applications/Bandwise.app
    cp -R "$app" /Applications/Bandwise.app
    open /Applications/Bandwise.app
    echo "Installed /Applications/Bandwise.app"
fi

if [ "${1:-}" = "package" ]; then
    mkdir -p dist
    zip="dist/Bandwise-$version.zip"
    rm -f "$zip"
    ditto -c -k --sequesterRsrc --keepParent "$app" "$zip"
    echo "Packaged $zip"

    # Disk image: the app beside a link to Applications, with the app icon as the volume icon.
    dmg="dist/Bandwise-$version.dmg"
    stage="$(mktemp -d)"
    trap 'rm -rf "$stage"' EXIT
    mkdir "$stage/root"
    ditto "$app" "$stage/root/Bandwise.app"
    ln -s /Applications "$stage/root/Applications"
    cp Resources/AppIcon.icns "$stage/root/.VolumeIcon.icns"
    # The custom-icon flag must be set on the mounted volume, so build writable, flag it, then compress.
    hdiutil create -volname Bandwise -srcfolder "$stage/root" -fs HFS+ -format UDRW -ov -quiet "$stage/rw.dmg"
    mkdir "$stage/mnt"
    hdiutil attach "$stage/rw.dmg" -nobrowse -mountpoint "$stage/mnt" -quiet
    SetFile -a C "$stage/mnt"
    hdiutil detach "$stage/mnt" -quiet
    rm -f "$dmg"
    hdiutil convert "$stage/rw.dmg" -format UDZO -ov -quiet -o "$dmg"
    echo "Packaged $dmg"
fi
