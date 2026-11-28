#!/usr/bin/env bash
# Builds NimbusCraft for one target and packages it with the bundled rclone.
#
#   scripts/package.sh <target> <name> <version>
#   scripts/package.sh aarch64-apple-darwin macos-arm64 0.1.0
#
# The result goes to dist/:
#   macOS:   NimbusCraft-<version>-<name>.zip (NimbusCraft.app)
#   Windows: NimbusCraft-<version>-<name>.zip
#   Linux:   NimbusCraft-<version>-<name>.tar.gz (with share/ for the
#            desktop file, the AppStream metadata, and the icons)
#
# macOS signature: with MACOS_SIGN_IDENTITY (a certificate SHA-1 hash or
# name) and optional MACOS_KEYCHAIN, the app gets a Developer ID signature
# with the hardened runtime and a secure timestamp, ready for notarization
# (scripts/notarize.sh). Without them, it gets an ad-hoc signature.
set -euo pipefail

target=$1
name=$2
version=$3
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

cargo build --release --locked -p nimbuscraft --target "$target"

exe=""
case "$target" in *windows*) exe=".exe" ;; esac
bin="target/$target/release/nimbuscraft$exe"

# build.rs downloads rclone into its OUT_DIR, in a folder named after the
# rclone version.
rclone_version=$(sed -n 's/^const RCLONE_VERSION: &str = "\(.*\)";/\1/p' crates/app/build.rs)
rclone=$(find "target/$target/release/build" -type f -path "*/out/$rclone_version/rclone$exe" | head -n 1)
if [ -z "$rclone" ]; then
    echo "The rclone binary from build.rs is missing." >&2
    exit 1
fi

# Spotlight skips a folder whose name ends in .noindex, so it does not
# offer this build copy of NimbusCraft.app next to the installed one.
stage="target/package.noindex/$name"
rm -rf "$stage"
mkdir -p "$stage" dist
package="NimbusCraft-$version-$name"

copy_licenses() {
    mkdir -p "$1"
    cp LICENSE-MIT LICENSE-APACHE ATTRIBUTION.md "$1/"
    cp licenses/rclone.txt "$1/rclone-LICENSE.txt"
    cp crates/app/assets/fonts/OFL-Inter.txt "$1/Inter-OFL.txt"
    cp crates/app/assets/icons/LICENSE-lucide.txt "$1/Lucide-LICENSE.txt"
}

case "$target" in
*apple-darwin)
    app="$stage/NimbusCraft.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$bin" "$app/Contents/MacOS/NimbusCraft"
    # Apple wants executables in Contents/MacOS, not in Resources.
    cp "$rclone" "$app/Contents/MacOS/rclone"
    cp crates/app/assets/NimbusCraft.icns "$app/Contents/Resources/NimbusCraft.icns"
    copy_licenses "$app/Contents/Resources/licenses"
    # CFBundleShortVersionString takes only digits and dots.
    plain_version=$(echo "$version" | sed 's/[^0-9.].*//')
    cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>NimbusCraft</string>
    <key>CFBundleDisplayName</key><string>NimbusCraft</string>
    <key>CFBundleIdentifier</key><string>io.github.cece46.nimbuscraft</string>
    <key>CFBundleExecutable</key><string>NimbusCraft</string>
    <key>CFBundleIconFile</key><string>NimbusCraft</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${plain_version:-0.0.0}</string>
    <key>CFBundleVersion</key><string>${plain_version:-0.0.0}</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
    identity="${MACOS_SIGN_IDENTITY:-}"
    if [ -n "$identity" ]; then
        sign=(codesign --force --options runtime --timestamp --sign "$identity")
        if [ -n "${MACOS_KEYCHAIN:-}" ]; then
            sign+=(--keychain "$MACOS_KEYCHAIN")
        fi
    else
        # Ad-hoc: Apple Silicon needs a signed bundle. Gatekeeper still
        # asks on the first start.
        sign=(codesign --force --sign -)
    fi
    # The inner executable first, then the bundle with its main executable.
    "${sign[@]}" "$app/Contents/MacOS/rclone"
    "${sign[@]}" "$app"
    codesign --verify --deep --strict "$app"
    ditto -c -k --norsrc --noextattr --keepParent "$app" "dist/$package.zip"
    ;;
*windows*)
    dir="$stage/NimbusCraft"
    mkdir -p "$dir"
    cp "$bin" "$dir/NimbusCraft.exe"
    cp "$rclone" "$dir/rclone.exe"
    copy_licenses "$dir/licenses"
    (cd "$stage" && 7z a -tzip "$root/dist/$package.zip" NimbusCraft >/dev/null)
    ;;
*linux*)
    dir="$stage/NimbusCraft"
    mkdir -p "$dir"
    cp "$bin" "$dir/nimbuscraft"
    cp "$rclone" "$dir/rclone"
    copy_licenses "$dir/licenses"
    # The desktop file, the AppStream metadata, and the icons, in the
    # layout of /usr/share. The AUR package and the Flatpak use them.
    mkdir -p "$dir/share/applications" "$dir/share/metainfo"
    cp packaging/linux/io.github.cece46.nimbuscraft.desktop "$dir/share/applications/"
    cp packaging/linux/io.github.cece46.nimbuscraft.metainfo.xml "$dir/share/metainfo/"
    cp -R packaging/linux/icons "$dir/share/icons"
    tar -C "$stage" -czf "dist/$package.tar.gz" NimbusCraft
    ;;
*)
    echo "No package format for $target." >&2
    exit 1
    ;;
esac

echo "dist/$(ls dist | grep -F "$package")"
