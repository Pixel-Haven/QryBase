#!/usr/bin/env python3
"""Bump QryBase semver (and optional build number) across all monorepo manifests."""

from __future__ import annotations

import argparse
import pathlib
import re
import sys

SEMVER_RE = re.compile(r"^(\d+)\.(\d+)\.(\d+)$")


def replace_or_fail(text: str, pattern: str, repl: str, label: str, flags: int = 0) -> str:
    updated, count = re.subn(pattern, repl, text, flags=flags)
    if count == 0:
        raise RuntimeError(f"Expected pattern not found while updating {label}")
    return updated


def main() -> int:
    parser = argparse.ArgumentParser(description="Bump QryBase version across all manifests.")
    parser.add_argument("version", help="Target semver version (e.g. 0.2.0 or v0.2.0)")
    parser.add_argument("--build-number", type=int, default=None, help="Optional integer build number")
    parser.add_argument("--skip-web", action="store_true", help="Do not update web/ download links yet (update after binaries upload)")
    parser.add_argument("--root", type=pathlib.Path, default=pathlib.Path(__file__).resolve().parent.parent)
    args = parser.parse_args()

    version = args.version.lstrip("v").strip()
    if not SEMVER_RE.match(version):
        print(f"ERROR: invalid semver version '{args.version}' (expected X.Y.Z)", file=sys.stderr)
        return 2

    root: pathlib.Path = args.root
    touched: list[str] = []

    # 1. Root Cargo.toml ([workspace.package] + internal qb-* workspace path deps)
    cargo_toml = root / "Cargo.toml"
    txt = cargo_toml.read_text(encoding="utf-8")
    txt = replace_or_fail(
        txt,
        r'(?m)^(\[workspace\.package\]\nversion\s*=\s*")\d+\.\d+\.\d+(")',
        rf"\g<1>{version}\g<2>",
        "Cargo.toml [workspace.package]",
    )
    txt = re.sub(
        r'(?m)^(qb-[a-z0-9-]+\s*=\s*\{\s*version\s*=\s*")\d+\.\d+\.\d+(",\s*path\s*=)',
        rf"\g<1>{version}\g<2>",
        txt,
    )
    cargo_toml.write_text(txt, encoding="utf-8")
    touched.append("Cargo.toml")

    # 2. linux/crates/app/Cargo.toml
    linux_toml = root / "linux/crates/app/Cargo.toml"
    txt = linux_toml.read_text(encoding="utf-8")
    txt = replace_or_fail(
        txt,
        r'(?m)^(version\s*=\s*")\d+\.\d+\.\d+(")',
        rf"\g<1>{version}\g<2>",
        "linux/crates/app/Cargo.toml",
    )
    linux_toml.write_text(txt, encoding="utf-8")
    touched.append("linux/crates/app/Cargo.toml")

    # 3. windows/QryBase.App/QryBase.App.csproj
    csproj = root / "windows/QryBase.App/QryBase.App.csproj"
    txt = csproj.read_text(encoding="utf-8")
    txt = replace_or_fail(txt, r"<Version>\d+\.\d+\.\d+</Version>", f"<Version>{version}</Version>", "QryBase.App.csproj Version")
    txt = replace_or_fail(txt, r"<AssemblyVersion>\d+\.\d+\.\d+\.\d+</AssemblyVersion>", f"<AssemblyVersion>{version}.0</AssemblyVersion>", "QryBase.App.csproj AssemblyVersion")
    txt = replace_or_fail(txt, r"<FileVersion>\d+\.\d+\.\d+\.\d+</FileVersion>", f"<FileVersion>{version}.0</FileVersion>", "QryBase.App.csproj FileVersion")
    csproj.write_text(txt, encoding="utf-8")
    touched.append("windows/QryBase.App/QryBase.App.csproj")

    # 4. windows/QryBase.App/Package.appxmanifest
    appx = root / "windows/QryBase.App/Package.appxmanifest"
    txt = appx.read_text(encoding="utf-8")
    txt = replace_or_fail(
        txt,
        r'(Name="PixelHaven\.QryBase"[\s\S]*?Version=")\d+\.\d+\.\d+\.\d+(")',
        rf"\g<1>{version}.0\g<2>",
        "Package.appxmanifest Identity Version",
    )
    appx.write_text(txt, encoding="utf-8")
    touched.append("windows/QryBase.App/Package.appxmanifest")

    # 4b. Native client OTA current_build numbers (Windows & Linux)
    if args.build_number is not None:
        for rel in ("windows/QryBase.App/MainWindow.xaml.cs", "linux/crates/app/src/main.rs"):
            p = root / rel
            if p.exists():
                txt = p.read_text(encoding="utf-8")
                updated, cnt = re.subn(r"current_build=\d+", f"current_build={args.build_number}", txt)
                if cnt > 0:
                    p.write_text(updated, encoding="utf-8")
                    touched.append(rel)

    # 5. apple/Scripts/bundle-macos-app.sh & scripts/build-releases.sh
    for rel in ("apple/Scripts/bundle-macos-app.sh", "scripts/build-releases.sh"):
        p = root / rel
        txt = p.read_text(encoding="utf-8")
        txt = replace_or_fail(
            txt,
            r'(?m)^(VERSION="\$\{QRYBASE_VERSION:-)\d+\.\d+\.\d+(\}")',
            rf"\g<1>{version}\g<2>",
            rel,
        )
        if args.build_number is not None:
            txt = replace_or_fail(
                txt,
                r'(?m)^(BUILD_NUMBER="\$\{QRYBASE_BUILD_NUMBER:-)\d+(\}")',
                rf"\g<1>{args.build_number}\g<2>",
                f"{rel} BUILD_NUMBER",
            )
        p.write_text(txt, encoding="utf-8")
        touched.append(rel)

    # 6. Web download links & llms.txt (skipped when --skip-web is set to prevent 404s before binaries upload)
    if not args.skip_web:
        art_pattern = r"((?:QryBase|qrybase-cli|qrybase-cloud)-)\d+\.\d+\.\d+(-(?:macos|linux|windows)-[A-Za-z0-9._-]+\.(?:dmg|zip|tar\.gz))"
        for rel in ("web/index.html", "web/agents.html", "web/llms.txt"):
            p = root / rel
            if not p.exists():
                continue
            txt = p.read_text(encoding="utf-8")
            txt = re.sub(
                r'(<span id="dl-version-tag" class="mono">)v\d+\.\d+\.\d+(</span>)',
                rf"\g<1>v{version}\g<2>",
                txt,
            )
            txt = re.sub(
                r"(## Direct Downloads \(v)\d+\.\d+\.\d+(\))",
                rf"\g<1>{version}\g<2>",
                txt,
            )
            txt = re.sub(art_pattern, rf"\g<1>{version}\g<2>", txt)
            p.write_text(txt, encoding="utf-8")
            touched.append(rel)

    print(f"Bumped version to {version} across {len(touched)} files: {', '.join(touched)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
