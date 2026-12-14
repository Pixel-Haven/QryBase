#!/usr/bin/env bash
# QryBase Multi-Platform Release Builder (by PixelHaven)
# Builds downloadable release artifacts into web/downloads/ and generates
# web/downloads/SHA256SUMS.txt + web/downloads/manifest.json.
set -euo pipefail

export PATH="$HOME/.cargo/bin:$HOME/.local/go/bin:$HOME/go/bin:$PATH"

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${QRYBASE_VERSION:-0.1.0}"
BUILD_NUMBER="${QRYBASE_BUILD_NUMBER:-2}"
RELEASE_NOTES="${QRYBASE_RELEASE_NOTES:-Multi-provider AI Assistant (OpenAI API/ChatGPT OAuth, Google Gemini, Claude API key, Ollama) and signed OTA updates dispatched from QryBase Cloud.}"
OUT_DIR="${ROOT_DIR}/web/downloads"
STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/qrybase-release-XXXXXX")"
cleanup() { rm -rf "${STAGE_DIR}"; }
trap cleanup EXIT

mkdir -p "${OUT_DIR}"

echo "=== QryBase v${VERSION} Release Pipeline ==="

# ------------------------------------------------------------------------------
# 1. macOS (Apple Silicon arm64): QryBase.app -> .dmg + .zip, plus qrybase CLI
# ------------------------------------------------------------------------------
if [[ "$(uname -s)" == "Darwin" ]]; then
  echo "[1/5] Building macOS Apple Silicon (arm64) .dmg, .zip, and CLI..."
  "${ROOT_DIR}/apple/Scripts/bundle-macos-app.sh"
  (cd "${ROOT_DIR}" && MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release -p qb-cli)

  DEV_ID_HASH="$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/^[[:space:]]*[0-9]*)[[:space:]]*\([0-9A-F]\{40\}\)[[:space:]]*"Developer ID Application:.*$/\1/p' | head -n 1 || true)"
  NOTARY_PROFILE="${QRYBASE_NOTARY_PROFILE:-}"
  if [[ -z "${NOTARY_PROFILE}" && -n "${DEV_ID_HASH}" ]]; then
    if xcrun notarytool history --keychain-profile "qrybase-notary" >/dev/null 2>&1; then
      NOTARY_PROFILE="qrybase-notary"
    fi
  fi

  # .zip via ditto (preserves resource forks, symlinks, and code signature)
  ZIP_PATH="${OUT_DIR}/QryBase-${VERSION}-macos-arm64.zip"
  rm -f "${ZIP_PATH}"
  ditto -c -k --sequesterRsrc --keepParent \
    "${ROOT_DIR}/apple/dist/QryBase.app" \
    "${ZIP_PATH}"

  if [[ -n "${DEV_ID_HASH}" && -n "${NOTARY_PROFILE}" ]]; then
    echo "  -> Submitting QryBase.app (.zip) to Apple notarization (profile: ${NOTARY_PROFILE})..."
    xcrun notarytool submit "${ZIP_PATH}" --keychain-profile "${NOTARY_PROFILE}" --wait
    xcrun stapler staple "${ROOT_DIR}/apple/dist/QryBase.app"
    # Re-zip the stapled .app so OTA downloads carry the stapled notarization ticket
    rm -f "${ZIP_PATH}"
    ditto -c -k --sequesterRsrc --keepParent \
      "${ROOT_DIR}/apple/dist/QryBase.app" \
      "${ZIP_PATH}"
    spctl --assess --type execute --verbose=2 "${ROOT_DIR}/apple/dist/QryBase.app"
  fi

  # .dmg via hdiutil with /Applications drag-install symlink
  DMG_PATH="${OUT_DIR}/QryBase-${VERSION}-macos-arm64.dmg"
  DMG_STAGE="${STAGE_DIR}/macos-dmg"
  mkdir -p "${DMG_STAGE}"
  ditto "${ROOT_DIR}/apple/dist/QryBase.app" "${DMG_STAGE}/QryBase.app"
  ln -s /Applications "${DMG_STAGE}/Applications"
  rm -f "${DMG_PATH}"
  hdiutil create -volname "QryBase ${VERSION}" \
    -srcfolder "${DMG_STAGE}" \
    -ov -format UDZO \
    "${DMG_PATH}" >/dev/null

  if [[ -n "${DEV_ID_HASH}" ]]; then
    codesign --force --timestamp --sign "${DEV_ID_HASH}" "${DMG_PATH}"
    if [[ -n "${NOTARY_PROFILE}" ]]; then
      echo "  -> Submitting QryBase .dmg to Apple notarization (profile: ${NOTARY_PROFILE})..."
      xcrun notarytool submit "${DMG_PATH}" --keychain-profile "${NOTARY_PROFILE}" --wait
      xcrun stapler staple "${DMG_PATH}"
    fi
  fi

  # Standalone macOS CLI + MCP archive
  CLI_MAC_STAGE="${STAGE_DIR}/qrybase-cli-${VERSION}-macos-arm64"
  mkdir -p "${CLI_MAC_STAGE}"
  cp "${ROOT_DIR}/target/release/qrybase" "${CLI_MAC_STAGE}/qrybase"
  if [[ -n "${DEV_ID_HASH}" ]]; then
    codesign --force --options runtime --timestamp --sign "${DEV_ID_HASH}" --identifier dev.qrybase.cli "${CLI_MAC_STAGE}/qrybase"
  fi
  cp "${ROOT_DIR}/LICENSE" "${CLI_MAC_STAGE}/LICENSE"
  chmod +x "${CLI_MAC_STAGE}/qrybase"
  tar -C "${STAGE_DIR}" -czf "${OUT_DIR}/qrybase-cli-${VERSION}-macos-arm64.tar.gz" \
    "qrybase-cli-${VERSION}-macos-arm64"
fi

# ------------------------------------------------------------------------------
# 2. Self-Hosted Go Server (qrybase-cloud) for linux/amd64 and linux/arm64
# ------------------------------------------------------------------------------
echo "[2/5] Building qrybase-cloud server binaries (linux/amd64 & linux/arm64)..."
for ARCH in amd64 arm64; do
  CLOUD_STAGE="${STAGE_DIR}/qrybase-cloud-${VERSION}-linux-${ARCH}"
  mkdir -p "${CLOUD_STAGE}/deploy"
  (
    cd "${ROOT_DIR}/cloud"
    CGO_ENABLED=0 GOOS=linux GOARCH="${ARCH}" go build \
      -trimpath -ldflags="-s -w" \
      -o "${CLOUD_STAGE}/qrybase-cloud" \
      ./cmd/qrybase-cloud
  )
  cp "${ROOT_DIR}/cloud/deploy/docker-compose.yml" \
     "${ROOT_DIR}/cloud/deploy/Caddyfile" \
     "${ROOT_DIR}/cloud/deploy/.env.example" \
     "${CLOUD_STAGE}/deploy/"
  cp "${ROOT_DIR}/LICENSE" "${CLOUD_STAGE}/LICENSE"
  tar -C "${STAGE_DIR}" -czf "${OUT_DIR}/qrybase-cloud-${VERSION}-linux-${ARCH}.tar.gz" \
    "qrybase-cloud-${VERSION}-linux-${ARCH}"
done

# ------------------------------------------------------------------------------
# 3. Linux GTK 4 + CLI tarballs via Docker (arm64 & amd64)
# ------------------------------------------------------------------------------
build_linux_arch() {
  local ARCH="$1"
  local CARGO_VOL="qrybase-linux-cargo-${ARCH}"
  local TARGET_VOL="qrybase-linux-target-${ARCH}"
  if [[ "${ARCH}" == "arm64" ]]; then
    CARGO_VOL="qrybase-linux-cargo"
    TARGET_VOL="qrybase-linux-target"
  fi
  echo "[3/5] Building Linux GTK 4 + CLI (${ARCH}) in ubuntu:24.04 Docker..."
  docker run --rm --platform "linux/${ARCH}" \
    -v "${ROOT_DIR}":/src \
    -v "${CARGO_VOL}":/root/.cargo \
    -v "${TARGET_VOL}":/linux-target \
    -e VERSION="${VERSION}" \
    -e ARCH="${ARCH}" \
    ubuntu:24.04 bash -lc '
      set -euo pipefail
      export DEBIAN_FRONTEND=noninteractive
      apt-get update -qq >/dev/null
      apt-get install -y -qq build-essential pkg-config libgtk-4-dev libadwaita-1-dev libsqlite3-dev libssl-dev curl ca-certificates >/dev/null
      if ! command -v cargo >/dev/null 2>&1; then
        curl -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable --profile minimal >/dev/null 2>&1
      fi
      export PATH="$HOME/.cargo/bin:$PATH"
      CARGO_TARGET_DIR=/linux-target cargo build --manifest-path /src/linux/Cargo.toml --release
      CARGO_TARGET_DIR=/linux-target cargo build --manifest-path /src/Cargo.toml --release -p qb-cli

      PKG="/tmp/QryBase-${VERSION}-linux-${ARCH}"
      rm -rf "${PKG}"
      mkdir -p "${PKG}/bin" "${PKG}/share/applications" "${PKG}/share/icons/hicolor/scalable/apps"
      cp /linux-target/release/qrybase-linux "${PKG}/bin/qrybase-linux"
      cp /linux-target/release/qrybase "${PKG}/bin/qrybase"
      cp /src/linux/packaging/dev.qrybase.QryBase.desktop "${PKG}/share/applications/"
      cp /src/brand/icons/qrybase-icon.svg "${PKG}/share/icons/hicolor/scalable/apps/dev.qrybase.QryBase.svg"
      cp /src/LICENSE "${PKG}/LICENSE"
      cat > "${PKG}/install.sh" <<INSTALL
#!/usr/bin/env bash
set -euo pipefail
PREFIX="\${HOME}/.local"
mkdir -p "\${PREFIX}/bin" "\${PREFIX}/share/applications" "\${PREFIX}/share/icons/hicolor/scalable/apps"
cp bin/qrybase-linux bin/qrybase "\${PREFIX}/bin/"
cp share/applications/dev.qrybase.QryBase.desktop "\${PREFIX}/share/applications/"
cp share/icons/hicolor/scalable/apps/dev.qrybase.QryBase.svg "\${PREFIX}/share/icons/hicolor/scalable/apps/"
echo "Installed QryBase to \${PREFIX}/bin/qrybase-linux and \${PREFIX}/bin/qrybase"
INSTALL
      chmod +x "${PKG}/bin/qrybase-linux" "${PKG}/bin/qrybase" "${PKG}/install.sh"
      tar -C /tmp -czf "/src/web/downloads/QryBase-${VERSION}-linux-${ARCH}.tar.gz" "QryBase-${VERSION}-linux-${ARCH}"

      CLIPKG="/tmp/qrybase-cli-${VERSION}-linux-${ARCH}"
      rm -rf "${CLIPKG}"
      mkdir -p "${CLIPKG}"
      cp /linux-target/release/qrybase "${CLIPKG}/qrybase"
      cp /src/LICENSE "${CLIPKG}/LICENSE"
      tar -C /tmp -czf "/src/web/downloads/qrybase-cli-${VERSION}-linux-${ARCH}.tar.gz" "qrybase-cli-${VERSION}-linux-${ARCH}"
    '
}

if [[ "${SKIP_LINUX_ARM64:-0}" != "1" ]]; then
  build_linux_arch arm64
fi
if [[ "${SKIP_LINUX_AMD64:-0}" != "1" ]]; then
  build_linux_arch amd64
fi

# ------------------------------------------------------------------------------
# 4. Windows (x86_64) CLI + Core FFI DLL cross-compile via mingw-w64 Docker
# ------------------------------------------------------------------------------
if [[ "${SKIP_WINDOWS_CROSS:-0}" != "1" ]]; then
  echo "[4/5] Cross-compiling Windows x86_64 CLI + qb_ffi.dll via mingw-w64 Docker..."
  docker run --rm \
    -v "${ROOT_DIR}":/src \
    -v qrybase-win-cargo:/root/.cargo \
    -v qrybase-win-target:/win-target \
    -e VERSION="${VERSION}" \
    ubuntu:24.04 bash -lc '
      set -euo pipefail
      export DEBIAN_FRONTEND=noninteractive
      apt-get update -qq >/dev/null
      apt-get install -y -qq build-essential cmake mingw-w64 zip curl ca-certificates >/dev/null
      if ! command -v cargo >/dev/null 2>&1; then
        curl -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable --profile minimal >/dev/null 2>&1
      fi
      export PATH="$HOME/.cargo/bin:$PATH"
      rustup target add x86_64-pc-windows-gnu >/dev/null
      export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc
      export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++
      export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
      export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
      CARGO_TARGET_DIR=/win-target cargo build --manifest-path /src/Cargo.toml --release --target x86_64-pc-windows-gnu -p qb-cli -p qb-ffi

      WINPKG="/tmp/qrybase-cli-${VERSION}-windows-x86_64"
      rm -rf "${WINPKG}"
      mkdir -p "${WINPKG}"
      cp /win-target/x86_64-pc-windows-gnu/release/qrybase.exe "${WINPKG}/qrybase.exe"
      cp /win-target/x86_64-pc-windows-gnu/release/qb_ffi.dll "${WINPKG}/qb_ffi.dll"
      cp /src/core/crates/qb-ffi/include/qrybase_ffi.h "${WINPKG}/qrybase_ffi.h"
      cp /src/LICENSE "${WINPKG}/LICENSE"
      (cd /tmp && rm -f "/src/web/downloads/qrybase-cli-${VERSION}-windows-x86_64.zip" && zip -qr "/src/web/downloads/qrybase-cli-${VERSION}-windows-x86_64.zip" "qrybase-cli-${VERSION}-windows-x86_64")
    '
fi

# ------------------------------------------------------------------------------
# 5. Generate SHA256SUMS.txt and manifest.json
# ------------------------------------------------------------------------------
echo "[5/5] Generating SHA256SUMS.txt and manifest.json..."
python3 - "${OUT_DIR}" "${VERSION}" "${BUILD_NUMBER}" "${RELEASE_NOTES}" "$(git -C "${ROOT_DIR}" rev-parse --short HEAD 2>/dev/null || echo dev)" <<'PY'
import hashlib, json, os, pathlib, sys
from datetime import datetime, timezone

out_dir = pathlib.Path(sys.argv[1])
version = sys.argv[2]
build_number = int(sys.argv[3])
release_notes = sys.argv[4]
commit = sys.argv[5]

META = {
    f"QryBase-{version}-macos-arm64.dmg": ("macos", "arm64", "desktop", "macOS 14+ Apple Silicon Installer (.dmg)"),
    f"QryBase-{version}-macos-arm64.zip": ("macos", "arm64", "desktop", "macOS 14+ Apple Silicon App Archive (.zip)"),
    f"QryBase-{version}-linux-amd64.tar.gz": ("linux", "amd64", "desktop", "Linux x86_64 GTK 4 Workbench + CLI (.tar.gz)"),
    f"QryBase-{version}-linux-arm64.tar.gz": ("linux", "arm64", "desktop", "Linux ARM64 GTK 4 Workbench + CLI (.tar.gz)"),
    f"qrybase-cli-{version}-macos-arm64.tar.gz": ("macos", "arm64", "cli", "macOS Apple Silicon CLI & MCP Server (.tar.gz)"),
    f"qrybase-cli-{version}-linux-amd64.tar.gz": ("linux", "amd64", "cli", "Linux x86_64 CLI & MCP Server (.tar.gz)"),
    f"qrybase-cli-{version}-linux-arm64.tar.gz": ("linux", "arm64", "cli", "Linux ARM64 CLI & MCP Server (.tar.gz)"),
    f"qrybase-cli-{version}-windows-x86_64.zip": ("windows", "x86_64", "cli", "Windows x64 CLI, MCP Server & qb_ffi.dll (.zip)"),
    f"qrybase-cloud-{version}-linux-amd64.tar.gz": ("linux", "amd64", "cloud", "Self-Hosted qrybase-cloud Server Linux x86_64 (.tar.gz)"),
    f"qrybase-cloud-{version}-linux-arm64.tar.gz": ("linux", "arm64", "cloud", "Self-Hosted qrybase-cloud Server Linux ARM64 (.tar.gz)"),
}

def human_size(n: int) -> str:
    for unit in ("B", "KB", "MB", "GB"):
        if n < 1024 or unit == "GB":
            return f"{n:.1f} {unit}" if unit != "B" else f"{n} B"
        n /= 1024
    return f"{n:.1f} GB"

artifacts = []
checksum_lines = []
for name in sorted(META.keys()):
    p = out_dir / name
    if not p.is_file():
        continue
    h = hashlib.sha256()
    with p.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    digest = h.hexdigest()
    size = p.stat().st_size
    plat, arch, kind, label = META[name]
    artifacts.append({
        "filename": name,
        "url": f"downloads/{name}",
        "platform": plat,
        "arch": arch,
        "kind": kind,
        "label": label,
        "size_bytes": size,
        "size_human": human_size(size),
        "sha256": digest,
    })
    checksum_lines.append(f"{digest}  {name}")

(out_dir / "SHA256SUMS.txt").write_text("\n".join(checksum_lines) + "\n", encoding="utf-8")
manifest = {
    "version": version,
    "build_number": build_number,
    "commit": commit,
    "built_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "release_notes": release_notes,
    "checksums_url": "downloads/SHA256SUMS.txt",
    "artifacts": artifacts,
}
(out_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
print(f"Generated manifest.json + SHA256SUMS.txt for {len(artifacts)} artifacts.")
for a in artifacts:
    print(f"  - {a['filename']} ({a['size_human']}) sha256={a['sha256'][:16]}...")
PY

echo "ALL_RELEASES_BUILT_OK"
