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

MACOS_SVG_RENDERER=""
ensure_macos_svg_renderer() {
  if [[ -n "${MACOS_SVG_RENDERER}" ]]; then
    return 0
  fi
  local src="${TMP_DIR}/svg2png.swift"
  local bin="${TMP_DIR}/svg2png"
  cat > "${src}" <<'SWIFT'
import AppKit
import Foundation
import WebKit

guard CommandLine.arguments.count == 4,
      let size = Int(CommandLine.arguments[3]),
      size > 0 else {
    fputs("usage: svg2png <input.svg> <output.png> <size>\n", stderr)
    exit(2)
}

let inputURL = URL(fileURLWithPath: CommandLine.arguments[1])
let outputURL = URL(fileURLWithPath: CommandLine.arguments[2])

guard let svgData = try? Data(contentsOf: inputURL) else {
    fputs("error: failed to read \(inputURL.path)\n", stderr)
    exit(1)
}
let b64 = svgData.base64EncodedString()
let html = """
<!doctype html>
<html>
<head>
<meta charset="utf-8">
<style>
  html, body { margin: 0; padding: 0; width: \(size)px; height: \(size)px; background: transparent; overflow: hidden; }
  img { display: block; width: \(size)px; height: \(size)px; }
</style>
</head>
<body><img src="data:image/svg+xml;base64,\(b64)"></body>
</html>
"""

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)

final class Renderer: NSObject, WKNavigationDelegate {
    let webView: WKWebView
    let size: Int
    let outputURL: URL
    var done = false

    init(size: Int, outputURL: URL) {
        self.size = size
        self.outputURL = outputURL
        let cfg = WKWebViewConfiguration()
        self.webView = WKWebView(frame: CGRect(x: 0, y: 0, width: size, height: size), configuration: cfg)
        super.init()
        self.webView.setValue(false, forKey: "drawsBackground")
        self.webView.navigationDelegate = self
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        let snapCfg = WKSnapshotConfiguration()
        snapCfg.rect = CGRect(x: 0, y: 0, width: size, height: size)
        snapCfg.snapshotWidth = NSNumber(value: size)
        webView.takeSnapshot(with: snapCfg) { image, error in
            if let error = error {
                fputs("error: WKWebView snapshot failed: \(error.localizedDescription)\n", stderr)
                exit(1)
            }
            guard let image = image,
                  let rep = NSBitmapImageRep(
                    bitmapDataPlanes: nil,
                    pixelsWide: self.size,
                    pixelsHigh: self.size,
                    bitsPerSample: 8,
                    samplesPerPixel: 4,
                    hasAlpha: true,
                    isPlanar: false,
                    colorSpaceName: .deviceRGB,
                    bytesPerRow: 0,
                    bitsPerPixel: 0
                  ) else {
                fputs("error: failed to allocate RGBA bitmap\n", stderr)
                exit(1)
            }
            rep.size = NSSize(width: self.size, height: self.size)
            NSGraphicsContext.saveGraphicsState()
            if let ctx = NSGraphicsContext(bitmapImageRep: rep) {
                NSGraphicsContext.current = ctx
                ctx.imageInterpolation = .high
                NSColor.clear.set()
                NSRect(x: 0, y: 0, width: self.size, height: self.size).fill()
                image.draw(
                    in: NSRect(x: 0, y: 0, width: self.size, height: self.size),
                    from: NSRect(origin: .zero, size: image.size),
                    operation: .sourceOver,
                    fraction: 1.0
                )
            }
            NSGraphicsContext.restoreGraphicsState()
            guard let pngData = rep.representation(using: .png, properties: [:]) else {
                fputs("error: failed to encode PNG\n", stderr)
                exit(1)
            }
            do {
                try pngData.write(to: self.outputURL, options: .atomic)
            } catch {
                fputs("error: failed to write \(self.outputURL.path): \(error.localizedDescription)\n", stderr)
                exit(1)
            }
            self.done = true
            CFRunLoopStop(CFRunLoopGetMain())
        }
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        fputs("error: WKWebView navigation failed: \(error.localizedDescription)\n", stderr)
        exit(1)
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        fputs("error: WKWebView provisional navigation failed: \(error.localizedDescription)\n", stderr)
        exit(1)
    }
}

let renderer = Renderer(size: size, outputURL: outputURL)
renderer.webView.loadHTMLString(html, baseURL: nil)

let deadline = Date().addingTimeInterval(30)
while !renderer.done && Date() < deadline {
    RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
}
if !renderer.done {
    fputs("error: timed out rendering SVG via WKWebView\n", stderr)
    exit(1)
}
SWIFT
  swiftc -O "${src}" -o "${bin}"
  MACOS_SVG_RENDERER="${bin}"
}

render_svg_to_png() {
  local src_svg="$1"
  local dst_png="$2"
  local size="$3"

  if command -v rsvg-convert >/dev/null 2>&1; then
    rsvg-convert -w "${size}" -h "${size}" "${src_svg}" -o "${dst_png}"
  elif [[ "$(uname -s)" == "Darwin" ]] && command -v swiftc >/dev/null 2>&1; then
    ensure_macos_svg_renderer
    "${MACOS_SVG_RENDERER}" "${src_svg}" "${dst_png}" "${size}"
  else
    echo "error: requires rsvg-convert (Linux/Homebrew) or macOS swiftc+WebKit (qlmanage flattens SVG onto opaque white)" >&2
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

echo "Verifying generated icon alpha/opacity invariants..."
python3 - "${PNG_DIR}/icon-1024.png" "${MACOS_PNG_DIR}/icon-1024.png" "${APPICONSET_DIR}/ios-1024x1024.png" <<'PY'
import struct
import sys
import zlib
from pathlib import Path

def inspect_png(path: Path):
    raw = path.read_bytes()
    if raw[:8] != b"\x89PNG\r\n\x1a\n":
        raise SystemExit(f"{path}: not a PNG")
    pos = 8
    w = h = depth = ctype = 0
    has_trns = False
    idat = bytearray()
    while pos < len(raw):
        length = struct.unpack(">I", raw[pos:pos+4])[0]
        chunk = raw[pos+4:pos+8]
        data = raw[pos+8:pos+8+length]
        pos += 12 + length
        if chunk == b"IHDR":
            w, h, depth, ctype, _, _, _ = struct.unpack(">IIBBBBB", data)
        elif chunk == b"tRNS":
            has_trns = True
        elif chunk == b"IDAT":
            idat.extend(data)
        elif chunk == b"IEND":
            break
    decomp = zlib.decompress(bytes(idat))
    # Row 0 pixel (0, 0): filter byte at index 0, first pixel immediately follows
    first_px = None
    if ctype == 6 and depth == 8:
        # For pixel (0,0) on row 0, left=0 and up=0 for all PNG filters (0..4), so raw byte == decoded byte
        first_px = tuple(decomp[1:5])
    return w, h, depth, ctype, has_trns, first_px

for transparent_path in [Path(sys.argv[1]), Path(sys.argv[2])]:
    w, h, depth, ctype, _, px = inspect_png(transparent_path)
    if (w, h) != (1024, 1024) or ctype != 6 or px is None or px[3] != 0:
        raise SystemExit(
            f"FAIL {transparent_path}: expected 1024x1024 RGBA with transparent corner (0,0) alpha==0, "
            f"got {w}x{h} color_type={ctype} corner={px}"
        )

ios_path = Path(sys.argv[3])
w, h, depth, ctype, has_trns, _ = inspect_png(ios_path)
if (w, h) != (1024, 1024) or ctype != 2 or has_trns:
    raise SystemExit(
        f"FAIL {ios_path}: expected opaque 1024x1024 24-bit RGB (color_type=2, no tRNS), "
        f"got {w}x{h} color_type={ctype} has_trns={has_trns}"
    )

print("OK: desktop/macOS icons verified transparent RGBA (corner alpha=0); iOS icon verified opaque RGB (color_type=2).")
PY

echo "Icon assets generated in ${OUT_DIR}"
