#!/usr/bin/env python3
"""Generate canonical SHA256SUMS.txt and manifest.json for a QryBase release directory."""

from __future__ import annotations

import argparse
import hashlib
import json
import pathlib
import sys
from datetime import datetime, timezone


def artifact_catalog(version: str) -> dict[str, tuple[str, str, str, str]]:
    return {
        f"QryBase-{version}-macos-arm64.dmg": (
            "macos",
            "arm64",
            "desktop",
            "macOS 14+ Apple Silicon Installer (.dmg)",
        ),
        f"QryBase-{version}-macos-arm64.zip": (
            "macos",
            "arm64",
            "desktop",
            "macOS 14+ Apple Silicon App Archive (.zip)",
        ),
        f"QryBase-{version}-linux-amd64.tar.gz": (
            "linux",
            "amd64",
            "desktop",
            "Linux x86_64 GTK 4 Workbench + CLI (.tar.gz)",
        ),
        f"QryBase-{version}-linux-arm64.tar.gz": (
            "linux",
            "arm64",
            "desktop",
            "Linux ARM64 GTK 4 Workbench + CLI (.tar.gz)",
        ),
        f"QryBase-{version}-windows-x86_64.zip": (
            "windows",
            "amd64",
            "desktop",
            "Windows x64 Native WinUI 3 Workbench + CLI (.zip)",
        ),
        f"QryBase-{version}-windows-arm64.zip": (
            "windows",
            "arm64",
            "desktop",
            "Windows ARM64 Native WinUI 3 Workbench + CLI (.zip)",
        ),
        f"qrybase-cli-{version}-macos-arm64.tar.gz": (
            "macos",
            "arm64",
            "cli",
            "macOS Apple Silicon CLI & MCP Server (.tar.gz)",
        ),
        f"qrybase-cli-{version}-linux-amd64.tar.gz": (
            "linux",
            "amd64",
            "cli",
            "Linux x86_64 CLI & MCP Server (.tar.gz)",
        ),
        f"qrybase-cli-{version}-linux-arm64.tar.gz": (
            "linux",
            "arm64",
            "cli",
            "Linux ARM64 CLI & MCP Server (.tar.gz)",
        ),
        f"qrybase-cli-{version}-windows-x86_64.zip": (
            "windows",
            "x86_64",
            "cli",
            "Windows x64 CLI, MCP Server & qb_ffi.dll (.zip)",
        ),
        f"qrybase-cloud-{version}-linux-amd64.tar.gz": (
            "linux",
            "amd64",
            "cloud",
            "Self-Hosted qrybase-cloud Server Linux x86_64 (.tar.gz)",
        ),
        f"qrybase-cloud-{version}-linux-arm64.tar.gz": (
            "linux",
            "arm64",
            "cloud",
            "Self-Hosted qrybase-cloud Server Linux ARM64 (.tar.gz)",
        ),
    }


def human_size(n: int) -> str:
    val = float(n)
    for unit in ("B", "KB", "MB", "GB"):
        if val < 1024.0 or unit == "GB":
            return f"{val:.1f} {unit}" if unit != "B" else f"{int(val)} B"
        val /= 1024.0
    return f"{val:.1f} GB"


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate QryBase SHA256SUMS.txt and manifest.json.")
    parser.add_argument("dir", type=pathlib.Path, help="Directory containing release artifacts")
    parser.add_argument("--version", required=True, help="Semver release version (without leading v)")
    parser.add_argument("--build-number", type=int, default=1)
    parser.add_argument("--commit", default="dev")
    parser.add_argument("--release-notes", default="")
    parser.add_argument("--out-dir", type=pathlib.Path, default=None, help="Output dir for manifest & checksums")
    args = parser.parse_args()

    version = args.version.lstrip("v").strip()
    art_dir: pathlib.Path = args.dir
    out_dir: pathlib.Path = args.out_dir or art_dir
    out_dir.mkdir(parents=True, exist_ok=True)

    meta = artifact_catalog(version)
    artifacts = []
    checksum_lines = []

    for name in sorted(meta.keys()):
        p = art_dir / name
        if not p.is_file():
            continue
        h = hashlib.sha256()
        with p.open("rb") as f:
            for chunk in iter(lambda: f.read(1 << 20), b""):
                h.update(chunk)
        digest = h.hexdigest()
        size = p.stat().st_size
        plat, arch, kind, label = meta[name]
        artifacts.append(
            {
                "filename": name,
                "url": f"downloads/{name}",
                "platform": plat,
                "arch": arch,
                "kind": kind,
                "label": label,
                "size_bytes": size,
                "size_human": human_size(size),
                "sha256": digest,
            }
        )
        checksum_lines.append(f"{digest}  {name}")

    if not artifacts:
        print(f"ERROR: no recognized QryBase v{version} artifacts found in {art_dir}", file=sys.stderr)
        return 1

    (out_dir / "SHA256SUMS.txt").write_text("\n".join(checksum_lines) + "\n", encoding="utf-8")
    manifest = {
        "version": version,
        "build_number": args.build_number,
        "commit": args.commit,
        "built_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "release_notes": args.release_notes or f"QryBase v{version}",
        "checksums_url": "downloads/SHA256SUMS.txt",
        "artifacts": artifacts,
    }
    (out_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")

    print(f"Generated manifest.json + SHA256SUMS.txt for {len(artifacts)} artifacts (v{version}, build {args.build_number}):")
    for a in artifacts:
        print(f"  - {a['filename']} ({a['size_human']}) sha256={a['sha256'][:16]}...")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
