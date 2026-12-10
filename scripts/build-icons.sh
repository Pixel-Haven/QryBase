#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ICON_DIR="${ROOT_DIR}/brand/icons"
OUT_DIR="${ICON_DIR}/generated"
PNG_DIR="${OUT_DIR}/png"
MACOS_PNG_DIR="${OUT_DIR}/macos-png"
APPICONSET_DIR="${OUT_DIR}/AppIcon.appiconset"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT

mkdir -p "${PNG_DIR}" "${MACOS_PNG_DIR}" "${APPICONSET_DIR}"

render_svg_to_png() {
  local src_svg="$1"
  local dst_png="$2"
  local size="$3"

  if command -v rsvg-convert >/dev/null 2>&1; then
    rsvg-convert -w "${size}" -h "${size}" "${src_svg}" -o "${dst_png}"
  elif command -v qlmanage >/dev/null 2>&1; then
    local qtmp="${TMP_DIR}/ql_${RANDOM}"
    mkdir -p "${qtmp}"
    qlmanage -t -s "${size}" -o "${qtmp}" "${src_svg}" >/dev/null 2>&1
    local rendered="${qtmp}/$(basename "${src_svg}").png"
    if [[ ! -f "${rendered}" ]]; then
      echo "error: qlmanage failed to render ${src_svg}" >&2
      exit 1
    fi
    sips -z "${size}" "${size}" "${rendered}" --out "${dst_png}" >/dev/null
  else
    echo "error: requires rsvg-convert (Linux/Homebrew) or qlmanage+sips (macOS)" >&2
    exit 1
  fi
}

echo "Rendering master 1024x1024 PNGs..."
render_svg_to_png "${ICON_DIR}/qrybase-icon.svg" "${PNG_DIR}/icon-1024.png" 1024
render_svg_to_png "${ICON_DIR}/qrybase-icon-macos.svg" "${MACOS_PNG_DIR}/icon-1024.png" 1024

echo "Generating multi-resolution PNGs (Linux / Web / Windows)..."
for sz in 16 24 32 48 64 128 256 512; do
  if command -v sips >/dev/null 2>&1; then
    sips -z "${sz}" "${sz}" "${PNG_DIR}/icon-1024.png" --out "${PNG_DIR}/icon-${sz}.png" >/dev/null
    sips -z "${sz}" "${sz}" "${MACOS_PNG_DIR}/icon-1024.png" --out "${MACOS_PNG_DIR}/icon-${sz}.png" >/dev/null
  else
    render_svg_to_png "${ICON_DIR}/qrybase-icon.svg" "${PNG_DIR}/icon-${sz}.png" "${sz}"
    render_svg_to_png "${ICON_DIR}/qrybase-icon-macos.svg" "${MACOS_PNG_DIR}/icon-${sz}.png" "${sz}"
  fi
done

echo "Packing Windows QryBase.ico and Web favicon.ico..."
python3 - "${PNG_DIR}" "${OUT_DIR}/QryBase.ico" "${OUT_DIR}/favicon.ico" <<'PY'
import struct
import sys
from pathlib import Path

png_dir = Path(sys.argv[1])
ico_out = Path(sys.argv[2])
fav_out = Path(sys.argv[3])

def write_ico(out_path: Path, sizes: list[int]) -> None:
    entries = []
    for sz in sizes:
        data = (png_dir / f"icon-{sz}.png").read_bytes()
        entries.append((sz, data))
    header = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    directory = bytearray()
    payload = bytearray()
    for sz, data in entries:
        dim = 0 if sz >= 256 else sz
        directory += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        payload += data
        offset += len(data)
    out_path.write_bytes(header + directory + payload)

write_ico(ico_out, [16, 24, 32, 48, 64, 128, 256])
write_ico(fav_out, [16, 32, 48])
PY

echo "Building Xcode AppIcon.appiconset..."
cp "${MACOS_PNG_DIR}/icon-16.png"   "${APPICONSET_DIR}/mac-16x16.png"
cp "${MACOS_PNG_DIR}/icon-32.png"   "${APPICONSET_DIR}/mac-16x16@2x.png"
cp "${MACOS_PNG_DIR}/icon-32.png"   "${APPICONSET_DIR}/mac-32x32.png"
cp "${MACOS_PNG_DIR}/icon-64.png"   "${APPICONSET_DIR}/mac-32x32@2x.png"
cp "${MACOS_PNG_DIR}/icon-128.png"  "${APPICONSET_DIR}/mac-128x128.png"
cp "${MACOS_PNG_DIR}/icon-256.png"  "${APPICONSET_DIR}/mac-128x128@2x.png"
cp "${MACOS_PNG_DIR}/icon-256.png"  "${APPICONSET_DIR}/mac-256x256.png"
cp "${MACOS_PNG_DIR}/icon-512.png"  "${APPICONSET_DIR}/mac-256x256@2x.png"
cp "${MACOS_PNG_DIR}/icon-512.png"  "${APPICONSET_DIR}/mac-512x512.png"
cp "${MACOS_PNG_DIR}/icon-1024.png" "${APPICONSET_DIR}/mac-512x512@2x.png"
cp "${PNG_DIR}/icon-1024.png"       "${APPICONSET_DIR}/ios-1024x1024.png"

cat > "${APPICONSET_DIR}/Contents.json" <<'JSON'
{
  "images": [
    { "filename": "ios-1024x1024.png", "idiom": "universal", "platform": "ios", "size": "1024x1024" },
    { "filename": "mac-16x16.png", "idiom": "mac", "scale": "1x", "size": "16x16" },
    { "filename": "mac-16x16@2x.png", "idiom": "mac", "scale": "2x", "size": "16x16" },
    { "filename": "mac-32x32.png", "idiom": "mac", "scale": "1x", "size": "32x32" },
    { "filename": "mac-32x32@2x.png", "idiom": "mac", "scale": "2x", "size": "32x32" },
    { "filename": "mac-128x128.png", "idiom": "mac", "scale": "1x", "size": "128x128" },
    { "filename": "mac-128x128@2x.png", "idiom": "mac", "scale": "2x", "size": "128x128" },
    { "filename": "mac-256x256.png", "idiom": "mac", "scale": "1x", "size": "256x256" },
    { "filename": "mac-256x256@2x.png", "idiom": "mac", "scale": "2x", "size": "256x256" },
    { "filename": "mac-512x512.png", "idiom": "mac", "scale": "1x", "size": "512x512" },
    { "filename": "mac-512x512@2x.png", "idiom": "mac", "scale": "2x", "size": "512x512" }
  ],
  "info": {
    "author": "QryBase build-icons.sh",
    "version": 1
  }
}
JSON

if command -v iconutil >/dev/null 2>&1; then
  echo "Building macOS QryBase.icns..."
  ICONSET="${TMP_DIR}/QryBase.iconset"
  mkdir -p "${ICONSET}"
  cp "${MACOS_PNG_DIR}/icon-16.png"   "${ICONSET}/icon_16x16.png"
  cp "${MACOS_PNG_DIR}/icon-32.png"   "${ICONSET}/icon_16x16@2x.png"
  cp "${MACOS_PNG_DIR}/icon-32.png"   "${ICONSET}/icon_32x32.png"
  cp "${MACOS_PNG_DIR}/icon-64.png"   "${ICONSET}/icon_32x32@2x.png"
  cp "${MACOS_PNG_DIR}/icon-128.png"  "${ICONSET}/icon_128x128.png"
  cp "${MACOS_PNG_DIR}/icon-256.png"  "${ICONSET}/icon_128x128@2x.png"
  cp "${MACOS_PNG_DIR}/icon-256.png"  "${ICONSET}/icon_256x256.png"
  cp "${MACOS_PNG_DIR}/icon-512.png"  "${ICONSET}/icon_256x256@2x.png"
  cp "${MACOS_PNG_DIR}/icon-512.png"  "${ICONSET}/icon_512x512.png"
  cp "${MACOS_PNG_DIR}/icon-1024.png" "${ICONSET}/icon_512x512@2x.png"
  iconutil -c icns "${ICONSET}" -o "${OUT_DIR}/QryBase.icns"
else
  echo "note: iconutil unavailable on this OS; skipped QryBase.icns"
fi

echo "Icon assets generated in ${OUT_DIR}"
