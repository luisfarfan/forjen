#!/bin/sh
# Builds FORJEN Desktop in release and packages it for this platform into desktop/dist:
#   macOS: FORJEN.app (bundle, ad hoc signed), FORJEN-Desktop-VERSION-ARCH-apple-darwin.app.zip (what the
#          release publishes, made with `ditto -c -k --keepParent`) and FORJEN-Desktop-VERSION.dmg;
#   Linux: forjen-desktop-VERSION-linux-ARCH.tar.gz with the binary, a .desktop entry, its icons and the licence.
# The app icon comes from ../brand/app-icon (the brand's one owner); nothing here draws or converts it.
# Signing is ad hoc only (`codesign --sign -`): this project has no Apple Developer ID, so nothing is signed
# with one or notarised, here or in the release. The release workflow (.github/workflows/desktop-release.yml)
# keeps a disabled step for both, driven by APPLE_* secrets, for when an identity exists.
# The app finds `forjen` on its own (PATH, ~/.cargo/bin, ~/.local/bin, /opt/homebrew/bin) or in
# FORJEN_DESKTOP_BIN; it does not ship one.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
target_dir=${CARGO_TARGET_DIR:-target}
cargo build --locked --release -p forjen-desktop
bin="$target_dir/release/forjen-desktop"
rm -rf dist && mkdir -p dist
case "$(uname -s)" in
Darwin)
    app=dist/FORJEN.app
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$bin" "$app/Contents/MacOS/forjen-desktop"
    cp ../brand/app-icon/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"
    cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>FORJEN</string>
  <key>CFBundleDisplayName</key><string>FORJEN</string>
  <key>CFBundleIdentifier</key><string>dev.forjen.desktop</string>
  <key>CFBundleExecutable</key><string>forjen-desktop</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
</dict>
</plist>
PLIST
    plutil -lint "$app/Contents/Info.plist"
    # Ad hoc: the bundle is sealed (its files cannot change unseen) but names no developer.
    codesign --force --deep --sign - "$app"
    codesign --verify --deep --strict "$app"
    arch=$(uname -m)
    [ "$arch" = arm64 ] && arch=aarch64
    ditto -c -k --keepParent "$app" "dist/FORJEN-Desktop-$version-$arch-apple-darwin.app.zip"
    mkdir -p dist/dmg-root
    cp -R "$app" dist/dmg-root/
    ln -s /Applications dist/dmg-root/Applications
    hdiutil create -quiet -volname "FORJEN Desktop" -srcfolder dist/dmg-root -ov -format UDZO "dist/FORJEN-Desktop-$version.dmg"
    rm -rf dist/dmg-root
    ;;
Linux)
    arch=$(uname -m)
    root="dist/forjen-desktop-$version-linux-$arch"
    mkdir -p "$root"
    cp "$bin" "$root/forjen-desktop"
    cp ../LICENSE "$root/" 2>/dev/null || true
    # The hicolor icons from brand/: copy them to ~/.local/share/icons/hicolor (or /usr/share/icons/hicolor).
    cp -R ../brand/app-icon/linux "$root/icons"
    cat > "$root/dev.forjen.desktop.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=FORJEN
Comment=The control center of FORJEN
Exec=forjen-desktop
Icon=forjen
Categories=Development;
Terminal=false
StartupWMClass=dev.forjen.desktop
DESKTOP
    tar -C dist -czf "$root.tar.gz" "$(basename "$root")"
    rm -rf "$root"
    ;;
*)
    echo "package.sh: $(uname -s) is not packaged yet; the binary is $bin" >&2
    exit 1
    ;;
esac
ls -l dist
