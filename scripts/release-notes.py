#!/usr/bin/env python3
"""Conventional Commits changelog generator and semver calculator for QryBase.

Uses Python standard library only so it runs identically in GitHub Actions and locally.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import pathlib
import re
import subprocess
import sys
from dataclasses import dataclass, field

SEMVER_TAG_RE = re.compile(r"^v(\d+)\.(\d+)\.(\d+)$")
CONVENTIONAL_RE = re.compile(
    r"^(?P<type>[a-zA-Z]+)(?:\((?P<scope>[^)]+)\))?(?P<breaking>!)?:\s*(?P<desc>.+)$"
)

SECTION_ORDER = [
    ("breaking", "Breaking Changes"),
    ("feat", "Added"),
    ("fix", "Fixed"),
    ("perf_sec", "Performance & Security"),
    ("docs", "Documentation & Web"),
    ("other", "Maintenance & CI"),
]


@dataclass
class CommitEntry:
    sha: str
    short_sha: str
    subject: str
    body: str
    author: str
    ctype: str
    scope: str
    description: str
    breaking: bool


def git(*args: str, check: bool = True) -> str:
    res = subprocess.run(
        ["git", *args],
        capture_output=True,
        text=True,
        check=False,
    )
    if check and res.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)} failed: {res.stderr.strip()}")
    return res.stdout.strip()


def list_semver_tags() -> list[tuple[tuple[int, int, int], str]]:
    raw = git("tag", "--list", "v*", check=False)
    out: list[tuple[tuple[int, int, int], str]] = []
    for line in raw.splitlines():
        t = line.strip()
        m = SEMVER_TAG_RE.match(t)
        if m:
            ver = (int(m.group(1)), int(m.group(2)), int(m.group(3)))
            out.append((ver, t))
    out.sort(key=lambda item: item[0])
    return out


def latest_semver_tag(exclude_tag: str | None = None) -> tuple[tuple[int, int, int], str] | None:
    tags = [item for item in list_semver_tags() if item[1] != exclude_tag]
    return tags[-1] if tags else None


def read_commits(from_ref: str | None, to_ref: str) -> list[CommitEntry]:
    rev_range = f"{from_ref}..{to_ref}" if from_ref else to_ref
    sep_rec = "\x1e"
    sep_fld = "\x1f"
    fmt = f"%H{sep_fld}%h{sep_fld}%s{sep_fld}%b{sep_fld}%an{sep_rec}"
    raw = git("log", "--no-merges", f"--pretty=format:{fmt}", rev_range, check=False)
    entries: list[CommitEntry] = []
    for rec in raw.split(sep_rec):
        rec = rec.strip()
        if not rec:
            continue
        parts = rec.split(sep_fld)
        if len(parts) < 5:
            continue
        sha, short_sha, subject, body, author = [p.strip() for p in parts[:5]]
        m = CONVENTIONAL_RE.match(subject)
        if m:
            ctype = m.group("type").lower()
            scope = (m.group("scope") or "").strip()
            desc = m.group("desc").strip()
            breaking = bool(m.group("breaking")) or (
                "BREAKING CHANGE:" in body or "BREAKING-CHANGE:" in body
            )
        else:
            ctype = "other"
            scope = ""
            desc = subject
            breaking = "BREAKING CHANGE:" in body or "BREAKING-CHANGE:" in body

        # Skip release bump boilerplate commits from changelog entries.
        if ctype == "chore" and scope == "release":
            continue

        entries.append(
            CommitEntry(
                sha=sha,
                short_sha=short_sha,
                subject=subject,
                body=body,
                author=author,
                ctype=ctype,
                scope=scope,
                description=desc,
                breaking=breaking,
            )
        )
    return entries


def compute_next_version(
    current: tuple[int, int, int] | None,
    commits: list[CommitEntry],
    bump: str,
) -> tuple[int, int, int]:
    major, minor, patch = current or (0, 1, 0)
    if current is None and bump in ("auto", "none"):
        return (0, 1, 0)
    if bump == "none":
        return (major, minor, patch)
    if bump == "major":
        return (major + 1, 0, 0)
    if bump == "minor":
        return (major, minor + 1, 0)
    if bump == "patch":
        return (major, minor, patch + 1)

    # bump == "auto"
    if not commits:
        return (major, minor, patch)

    has_breaking = any(c.breaking for c in commits)
    has_feat = any(c.ctype == "feat" for c in commits)

    if has_breaking:
        if major == 0:
            return (0, minor + 1, 0)
        return (major + 1, 0, 0)
    if has_feat:
        return (major, minor + 1, 0)
    return (major, minor, patch + 1)


def bucket_for(entry: CommitEntry) -> str:
    if entry.breaking:
        return "breaking"
    if entry.ctype == "feat":
        return "feat"
    if entry.ctype == "fix":
        return "fix"
    if entry.ctype in ("perf", "security"):
        return "perf_sec"
    if entry.ctype == "docs":
        return "docs"
    return "other"


def format_entry(entry: CommitEntry, repo: str) -> str:
    scope_prefix = f"**{entry.scope}:** " if entry.scope else ""
    link = f"[`{entry.short_sha}`](https://github.com/{repo}/commit/{entry.sha})"
    return f"- {scope_prefix}{entry.description} ({link})"


def render_markdown(
    version: str,
    commits: list[CommitEntry],
    repo: str,
    prev_tag: str | None,
    release_date: str,
    include_header: bool = True,
) -> str:
    grouped: dict[str, list[CommitEntry]] = {k: [] for k, _ in SECTION_ORDER}
    for c in commits:
        grouped[bucket_for(c)].append(c)

    lines: list[str] = []
    tag = f"v{version}"
    if include_header:
        if prev_tag and prev_tag != tag:
            lines.append(
                f"## [{tag}](https://github.com/{repo}/compare/{prev_tag}...{tag}) — {release_date}"
            )
        else:
            lines.append(
                f"## [{tag}](https://github.com/{repo}/releases/tag/{tag}) — {release_date}"
            )
        lines.append("")

    if not commits:
        lines.append("_Maintenance release with updated binaries and checksums._")
        lines.append("")
    else:
        for key, heading in SECTION_ORDER:
            items = grouped[key]
            if not items:
                continue
            lines.append(f"### {heading}")
            lines.append("")
            for item in items:
                lines.append(format_entry(item, repo))
            lines.append("")

    if prev_tag and prev_tag != tag:
        lines.append(
            f"**Full Changelog:** https://github.com/{repo}/compare/{prev_tag}...{tag}"
        )
        lines.append("")

    return "\n".join(lines).rstrip() + "\n"


def render_summary_line(version: str, commits: list[CommitEntry]) -> str:
    highlights: list[str] = []
    for preferred in ("feat", "fix", "perf"):
        for c in commits:
            if c.ctype == preferred and len(highlights) < 3:
                highlights.append(c.description.rstrip("."))
    if not highlights and commits:
        highlights = [c.description.rstrip(".") for c in commits[:2]]
    if not highlights:
        return f"QryBase v{version} multi-platform release."
    joined = "; ".join(highlights)
    if len(joined) > 220:
        return f"QryBase v{version}: {joined[:217].rstrip(' .')}..."
    return f"QryBase v{version}: {joined}."


def update_changelog_file(changelog_path: pathlib.Path, version: str, section_md: str) -> None:
    header = (
        "# Changelog\n\n"
        "All notable changes to **QryBase** are documented in this file.\n"
        "Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and "
        "[Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/).\n\n"
    )
    if changelog_path.exists():
        existing = changelog_path.read_text(encoding="utf-8")
    else:
        existing = header

    # Replace existing section for this exact version if present.
    pattern = re.compile(
        rf"(?ms)^## \[v{re.escape(version)}\].*?(?=^## \[|\Z)"
    )
    if pattern.search(existing):
        updated = pattern.sub(section_md.rstrip() + "\n\n", existing, count=1)
    else:
        first_section = re.search(r"(?m)^## \[", existing)
        if first_section:
            idx = first_section.start()
            updated = existing[:idx] + section_md.rstrip() + "\n\n" + existing[idx:]
        else:
            base = existing.rstrip() + "\n\n" if existing.strip() else header
            updated = base + section_md.rstrip() + "\n"

    changelog_path.write_text(updated.rstrip() + "\n", encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate QryBase release notes & next semver.")
    parser.add_argument("--repo", default="Pixel-Haven/QryBase", help="GitHub owner/repo")
    parser.add_argument("--from", dest="from_ref", default=None, help="Starting tag/commit")
    parser.add_argument("--to", dest="to_ref", default="HEAD", help="Ending ref (default HEAD)")
    parser.add_argument(
        "--bump",
        choices=["auto", "patch", "minor", "major", "none"],
        default="auto",
        help="Semver bump strategy when --version is not provided",
    )
    parser.add_argument("--version", dest="explicit_version", default=None, help="Explicit X.Y.Z version")
    parser.add_argument("--date", default=dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%d"))
    parser.add_argument("--output", type=pathlib.Path, default=None, help="Write Markdown notes to file")
    parser.add_argument("--no-header", action="store_true", help="Omit top ## [vX.Y.Z] heading")
    parser.add_argument("--update-changelog", type=pathlib.Path, default=None, help="Update CHANGELOG.md")
    parser.add_argument("--print-next-version", action="store_true")
    parser.add_argument("--print-next-tag", action="store_true")
    parser.add_argument("--summary-line", action="store_true")
    parser.add_argument("--json", dest="as_json", action="store_true")
    args = parser.parse_args()

    explicit_ver = args.explicit_version.lstrip("v") if args.explicit_version else None
    exclude_tag = f"v{explicit_ver}" if explicit_ver and args.from_ref is None else None
    prev_entry = latest_semver_tag(exclude_tag=exclude_tag)

    from_ref = args.from_ref
    if from_ref is None and prev_entry is not None:
        # Only use prev_tag as lower bound when it is an ancestor of to_ref and not identical to to_ref.
        prev_tag_name = prev_entry[1]
        is_anc = subprocess.run(
            ["git", "merge-base", "--is-ancestor", prev_tag_name, args.to_ref],
            capture_output=True,
            check=False,
        ).returncode == 0
        if is_anc:
            from_ref = prev_tag_name

    commits = read_commits(from_ref, args.to_ref)

    if explicit_ver:
        if not re.match(r"^\d+\.\d+\.\d+$", explicit_ver):
            print(f"ERROR: invalid semver version: {explicit_ver}", file=sys.stderr)
            return 2
        version = explicit_ver
    else:
        cur_tuple = prev_entry[0] if prev_entry else None
        nxt = compute_next_version(cur_tuple, commits, args.bump)
        version = f"{nxt[0]}.{nxt[1]}.{nxt[2]}"

    tag = f"v{version}"
    has_releasable = any(
        c.breaking or c.ctype in ("feat", "fix", "perf", "security") for c in commits
    )
    prev_tag_for_compare = from_ref if from_ref and SEMVER_TAG_RE.match(from_ref) else None
    section_md = render_markdown(
        version=version,
        commits=commits,
        repo=args.repo,
        prev_tag=prev_tag_for_compare,
        release_date=args.date,
        include_header=True,
    )
    notes_md = render_markdown(
        version=version,
        commits=commits,
        repo=args.repo,
        prev_tag=prev_tag_for_compare,
        release_date=args.date,
        include_header=not args.no_header,
    )
    summary = render_summary_line(version, commits)

    if args.update_changelog:
        update_changelog_file(args.update_changelog, version, section_md)

    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(notes_md, encoding="utf-8")

    if args.as_json:
        print(
            json.dumps(
                {
                    "version": version,
                    "tag": tag,
                    "previous_tag": prev_tag_for_compare or "",
                    "commit_count": len(commits),
                    "has_releasable_changes": has_releasable,
                    "summary": summary,
                },
                indent=2,
            )
        )
        return 0
    if args.print_next_version:
        print(version)
        return 0
    if args.print_next_tag:
        print(tag)
        return 0
    if args.summary_line:
        print(summary)
        return 0
    if not args.output and not args.update_changelog:
        sys.stdout.write(notes_md)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
