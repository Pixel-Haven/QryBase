#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP_BUNDLE="${ROOT_DIR}/apple/dist/QryBase.app"
CODESIGN_IDENTITY="${CODESIGN_IDENTITY:--}"
VERSION="${QRYBASE_VERSION:-0.1.0}"
BUILD_NUMBER="${QRYBASE_BUILD_NUMBER:-2}"

echo "1/4 Building release Rust libqb_ffi.a..."
(cd "${ROOT_DIR}" && MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release -p qb-ffi)

echo "2/4 Building native Swift macOS app (QryBaseMac)..."
# Force relink against freshly compiled Rust libqb_ffi.a even when Swift sources did not change.
rm -f "${ROOT_DIR}/apple/.build/release/QryBaseMac" \
      "${ROOT_DIR}/apple/.build/arm64-apple-macosx/release/QryBaseMac" \
      "${ROOT_DIR}/apple/.build/x86_64-apple-macosx/release/QryBaseMac"
(cd "${ROOT_DIR}/apple" && MACOSX_DEPLOYMENT_TARGET=14.0 swift build -c release --product QryBaseMac)

echo "3/4 Packaging ${APP_BUNDLE} with Concept B QryBase.icns..."
rm -rf "${APP_BUNDLE}"
mkdir -p "${APP_BUNDLE}/Contents/MacOS" "${APP_BUNDLE}/Contents/Resources"
cp "${ROOT_DIR}/apple/.build/release/QryBaseMac" "${APP_BUNDLE}/Contents/MacOS/QryBase"
cp "${ROOT_DIR}/brand/icons/generated/QryBase.icns" "${APP_BUNDLE}/Contents/Resources/QryBase.icns"

cat > "${APP_BUNDLE}/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>QryBase</string>
  <key>CFBundleExecutable</key><string>QryBase</string>
  <key>CFBundleIconFile</key><string>QryBase</string>
  <key>CFBundleIdentifier</key><string>dev.qrybase.app</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>QryBase</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleSupportedPlatforms</key>
  <array>
    <string>MacOSX</string>
  </array>
  <key>CFBundleVersion</key><string>${BUILD_NUMBER}</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>Copyright © 2026 PixelHaven. Licensed under Apache-2.0.</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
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

echo "4/4 Code-signing and verifying ${APP_BUNDLE} (identity: ${CODESIGN_IDENTITY})..."
codesign --force --deep --sign "${CODESIGN_IDENTITY}" --identifier dev.qrybase.app "${APP_BUNDLE}"
codesign --verify --deep --strict --verbose=2 "${APP_BUNDLE}"

echo "Built and verified native macOS app bundle: ${APP_BUNDLE}"
