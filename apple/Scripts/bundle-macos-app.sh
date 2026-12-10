#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP_BUNDLE="${ROOT_DIR}/apple/dist/QryBase.app"

echo "1/3 Building release Rust libqb_ffi.a..."
(cd "${ROOT_DIR}" && MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release -p qb-ffi)

echo "2/3 Building native Swift macOS app (QryBaseMac)..."
(cd "${ROOT_DIR}/apple" && swift build -c release --product QryBaseMac)

echo "3/3 Packaging ${APP_BUNDLE} with Concept B QryBase.icns..."
rm -rf "${APP_BUNDLE}"
mkdir -p "${APP_BUNDLE}/Contents/MacOS" "${APP_BUNDLE}/Contents/Resources"
cp "${ROOT_DIR}/apple/.build/release/QryBaseMac" "${APP_BUNDLE}/Contents/MacOS/QryBase"
cp "${ROOT_DIR}/brand/icons/generated/QryBase.icns" "${APP_BUNDLE}/Contents/Resources/QryBase.icns"

cat > "${APP_BUNDLE}/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleExecutable</key><string>QryBase</string>
  <key>CFBundleIconFile</key><string>QryBase</string>
  <key>CFBundleIdentifier</key><string>dev.qrybase.app</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>QryBase</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key><string>QryBase Deep Link &amp; OAuth</string>
      <key>CFBundleURLSchemes</key>
      <array>
        <string>qrybase</string>
        <string>dev.qrybase</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
PLIST

echo "Built native macOS app bundle: ${APP_BUNDLE}"
