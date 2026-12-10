#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ICON_DIR="${ROOT_DIR}/brand/icons"
OUT_DIR="${ICON_DIR}/generated"
PNG_DIR="${OUT_DIR}/png"
MACOS_PNG_DIR="${OUT_DIR}/macos-png"
APPICONSET_DIR="${OUT_DIR}/AppIcon.appiconset"
WIN_ASSETS_DIR="${ROOT_DIR}/windows/QryBase.App/Assets"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_DIR}"' EXIT

mkdir -p "${PNG_DIR}" "${MACOS_PNG_DIR}" "${APPICONSET_DIR}" "${WIN_ASSETS_DIR}"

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

echo "Rendering full-bleed opaque iOS 1024x1024 PNG (no alpha channel)..."
python3 - "${ICON_DIR}/qrybase-icon.svg" "${TMP_DIR}/qrybase-icon-ios.svg" <<'PY'
import re
import sys
from pathlib import Path

src = Path(sys.argv[1]).read_text(encoding="utf-8")
# Expand squircle tile to full 1024x1024 square so iOS hardware mask applies cleanly with zero corner transparency
ios_svg = src.replace('<rect x="24" y="24" width="976" height="976" rx="220"/>', '<rect x="0" y="0" width="1024" height="1024"/>')
ios_svg = ios_svg.replace('<rect x="24" y="24" width="976" height="976" rx="220" fill="url(#bg-carbon)"/>', '<rect x="0" y="0" width="1024" height="1024" fill="url(#bg-carbon)"/>')
ios_svg = ios_svg.replace('<rect x="24" y="24" width="976" height="976" rx="220" fill="url(#bg-sheen)"/>', '<rect x="0" y="0" width="1024" height="1024" fill="url(#bg-sheen)"/>')
ios_svg = re.sub(r'\s*<!-- Outer brushed silver squircle bezel -->[\s\S]*?</svg>', '\n</svg>', ios_svg)
Path(sys.argv[2]).write_text(ios_svg, encoding="utf-8")
PY

render_svg_to_png "${TMP_DIR}/qrybase-icon-ios.svg" "${TMP_DIR}/ios-rgba-1024.png" 1024

# Flatten RGBA PNG to opaque 24-bit RGB (color_type=2) over #191919 so App Store Connect accepts iOS icon (hasAlpha: no)
python3 - "${TMP_DIR}/ios-rgba-1024.png" "${APPICONSET_DIR}/ios-1024x1024.png" <<'PY'
import struct
import sys
import zlib
from pathlib import Path

BG = (0x19, 0x19, 0x19)

def paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c

def write_chunk(chunk_type: bytes, data: bytes) -> bytes:
    crc = zlib.crc32(chunk_type + data) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + chunk_type + data + struct.pack(">I", crc)

raw = Path(sys.argv[1]).read_bytes()
if raw[:8] != b"\x89PNG\r\n\x1a\n":
    raise SystemExit("Input is not a valid PNG")

pos = 8
width = height = bit_depth = color_type = 0
idat = bytearray()
while pos < len(raw):
    length = struct.unpack(">I", raw[pos:pos+4])[0]
    ctype = raw[pos+4:pos+8]
    cdata = raw[pos+8:pos+8+length]
    pos += 12 + length
    if ctype == b"IHDR":
        width, height, bit_depth, color_type, comp, filt, interlace = struct.unpack(">IIBBBBB", cdata)
        if bit_depth != 8 or comp != 0 or filt != 0 or interlace != 0:
            raise SystemExit(f"Unsupported PNG IHDR parameters: depth={bit_depth} interlace={interlace}")
    elif ctype == b"IDAT":
        idat.extend(cdata)
    elif ctype == b"IEND":
        break

if color_type == 2:
    # Already opaque 8-bit RGB
    Path(sys.argv[2]).write_bytes(raw)
    raise SystemExit(0)
if color_type != 6:
    raise SystemExit(f"Expected 8-bit RGB/RGBA PNG, got color_type={color_type}")

decomp = zlib.decompress(bytes(idat))
bpp = 4
stride = width * bpp
prev = bytearray(stride)
rgb_out = bytearray()
idx = 0
for _ in range(height):
    ftype = decomp[idx]
    idx += 1
    row = bytearray(decomp[idx:idx+stride])
    idx += stride
    if ftype == 1:  # Sub
        for i in range(bpp, stride):
            row[i] = (row[i] + row[i - bpp]) & 0xFF
    elif ftype == 2:  # Up
        for i in range(stride):
            row[i] = (row[i] + prev[i]) & 0xFF
    elif ftype == 3:  # Average
        for i in range(stride):
            left = row[i - bpp] if i >= bpp else 0
            row[i] = (row[i] + ((left + prev[i]) >> 1)) & 0xFF
    elif ftype == 4:  # Paeth
        for i in range(stride):
            a = row[i - bpp] if i >= bpp else 0
            b = prev[i]
            c = prev[i - bpp] if i >= bpp else 0
            row[i] = (row[i] + paeth(a, b, c)) & 0xFF
    elif ftype != 0:
        raise SystemExit(f"Unknown PNG filter type {ftype}")

    rgb_out.append(0)  # filter type 0 (None)
    for x in range(0, stride, 4):
        r, g, b, a = row[x], row[x+1], row[x+2], row[x+3]
        if a == 255:
            rgb_out.extend((r, g, b))
        elif a == 0:
            rgb_out.extend(BG)
        else:
            inv = 255 - a
            rgb_out.append((r * a + BG[0] * inv + 127) // 255)
            rgb_out.append((g * a + BG[1] * inv + 127) // 255)
            rgb_out.append((b * a + BG[2] * inv + 127) // 255)
    prev = row

ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
compressed = zlib.compress(bytes(rgb_out), level=9)
out_bytes = b"\x89PNG\r\n\x1a\n" + write_chunk(b"IHDR", ihdr) + write_chunk(b"IDAT", compressed) + write_chunk(b"IEND", b"")
Path(sys.argv[2]).write_bytes(out_bytes)
PY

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

echo "Generating Windows MSIX logo PNGs..."
if command -v sips >/dev/null 2>&1; then
  sips -z 44 44 "${PNG_DIR}/icon-1024.png" --out "${WIN_ASSETS_DIR}/Square44x44Logo.png" >/dev/null
  sips -z 50 50 "${PNG_DIR}/icon-1024.png" --out "${WIN_ASSETS_DIR}/StoreLogo.png" >/dev/null
  sips -z 150 150 "${PNG_DIR}/icon-1024.png" --out "${WIN_ASSETS_DIR}/Square150x150Logo.png" >/dev/null
else
  render_svg_to_png "${ICON_DIR}/qrybase-icon.svg" "${WIN_ASSETS_DIR}/Square44x44Logo.png" 44
  render_svg_to_png "${ICON_DIR}/qrybase-icon.svg" "${WIN_ASSETS_DIR}/StoreLogo.png" 50
  render_svg_to_png "${ICON_DIR}/qrybase-icon.svg" "${WIN_ASSETS_DIR}/Square150x150Logo.png" 150
fi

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
