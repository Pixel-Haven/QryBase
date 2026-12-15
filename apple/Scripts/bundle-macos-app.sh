#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP_BUNDLE="${ROOT_DIR}/apple/dist/QryBase.app"
CODESIGN_IDENTITY="${CODESIGN_IDENTITY:-auto}"
REQUIRE_DEVELOPER_ID="${REQUIRE_DEVELOPER_ID:-0}"
VERSION="${QRYBASE_VERSION:-0.2.1}"
BUILD_NUMBER="${QRYBASE_BUILD_NUMBER:-10}"

resolve_codesign_identity() {
  if [[ "${CODESIGN_IDENTITY}" != "auto" ]]; then
    echo "${CODESIGN_IDENTITY}"
    return
  fi
  local dev_id
  dev_id="$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/^[[:space:]]*[0-9]*)[[:space:]]*\([0-9A-F]\{40\}\)[[:space:]]*"Developer ID Application:.*$/\1/p' | head -n 1 || true)"
  if [[ -n "${dev_id}" ]]; then
    echo "${dev_id}"
    return
  fi
  if [[ "${REQUIRE_DEVELOPER_ID}" == "1" ]]; then
    echo "ERROR: REQUIRE_DEVELOPER_ID=1 set, but no valid 'Developer ID Application' certificate was found in Keychain." >&2
    echo "Create one in Xcode -> Settings -> Accounts -> Manage Certificates -> '+' -> Developer ID Application." >&2
    exit 1
  fi
  local apple_dev
  apple_dev="$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/^[[:space:]]*[0-9]*)[[:space:]]*\([0-9A-F]\{40\}\)[[:space:]]*"Apple Development:.*$/\1/p' | head -n 1 || true)"
  if [[ -n "${apple_dev}" ]]; then
    echo "${apple_dev}"
    return
  fi
  echo "-"
}

extract_team_ou() {
  local ident="$1"
  local label
  label="$(security find-identity -v -p codesigning 2>/dev/null | awk -v id="${ident}" '$0 ~ id { sub(/^[^"]*"/, ""); sub(/".*$/, ""); print; exit }' || true)"
  if [[ -z "${label}" ]]; then
    label="${ident}"
  fi
  security find-certificate -c "${label}" -p 2>/dev/null \
    | /usr/bin/openssl x509 -noout -subject -nameopt RFC2253 2>/dev/null \
    | sed -n 's/.*OU=\([^,\/]*\).*/\1/p' | head -n 1 || true
}

RESOLVED_IDENTITY="$(resolve_codesign_identity)"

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

echo "4/4 Code-signing and verifying ${APP_BUNDLE} (identity: ${RESOLVED_IDENTITY})..."
if [[ "${RESOLVED_IDENTITY}" == "-" ]]; then
  codesign --force --deep --sign "-" --identifier dev.qrybase.app "${APP_BUNDLE}"
else
  TEAM_OU="$(extract_team_ou "${RESOLVED_IDENTITY}")"
  if [[ -n "${TEAM_OU}" ]]; then
    # Pin designated requirement to bundle ID + Apple CA + Team OU so macOS Keychain
    # "Always Allow" persists across every OTA build and across Apple Development -> Developer ID transitions.
    DESIGNATED_REQ="designated => identifier \"dev.qrybase.app\" and anchor apple generic and certificate leaf[subject.OU] = \"${TEAM_OU}\""
    codesign --force --deep --options runtime --timestamp \
      --sign "${RESOLVED_IDENTITY}" \
      --identifier dev.qrybase.app \
      --requirements "=${DESIGNATED_REQ}" \
      "${APP_BUNDLE}"
  else
    codesign --force --deep --options runtime --timestamp \
      --sign "${RESOLVED_IDENTITY}" \
      --identifier dev.qrybase.app \
      "${APP_BUNDLE}"
  fi
fi
codesign --verify --deep --strict --verbose=2 "${APP_BUNDLE}"

echo "Built and verified native macOS app bundle: ${APP_BUNDLE}"
