#!/usr/bin/env bash
# Automated one-command release helper for QryBase maintainers.
# Computes next semver from Conventional Commits, bumps all manifests, updates CHANGELOG.md,
# creates an annotated Git tag vX.Y.Z, and optionally pushes main + tag to trigger GitHub Releases CI.
#
# Usage:
#   ./scripts/cut-release.sh [auto|patch|minor|major|X.Y.Z] [--build-number N] [--push]
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${ROOT_DIR}"

BUMP_ARG="${1:-auto}"
shift || true

BUILD_NUMBER=""
DO_PUSH="0"
SKIP_WEB="0"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --build-number)
      BUILD_NUMBER="$2"
      shift 2
      ;;
    --push)
      DO_PUSH="1"
      shift
      ;;
    --skip-web)
      SKIP_WEB="1"
      shift
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

if [[ -n "$(git status --porcelain)" ]]; then
  echo "ERROR: working tree is not clean. Commit or stash changes before cutting a release." >&2
  exit 1
fi

if [[ "${BUMP_ARG}" =~ ^v?[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  NEXT_VERSION="${BUMP_ARG#v}"
else
  NEXT_VERSION="$(python3 scripts/release-notes.py --bump "${BUMP_ARG}" --print-next-version)"
fi
NEXT_TAG="v${NEXT_VERSION}"

if git rev-parse "${NEXT_TAG}" >/dev/null 2>&1; then
  echo "ERROR: tag ${NEXT_TAG} already exists." >&2
  exit 1
fi

if [[ -z "${BUILD_NUMBER}" ]]; then
  CURRENT_BUILD="$(python3 -c 'import json, pathlib; p = pathlib.Path("web/downloads/manifest.json"); print(json.loads(p.read_text()).get("build_number", 0) if p.exists() else 0)')"
  BUILD_NUMBER="$((CURRENT_BUILD + 1))"
fi

echo "=== Cutting QryBase ${NEXT_TAG} (build ${BUILD_NUMBER}) ==="

BUMP_ARGS=("${NEXT_VERSION}" --build-number "${BUILD_NUMBER}")
if [[ "${SKIP_WEB}" == "1" ]]; then
  BUMP_ARGS+=(--skip-web)
fi
python3 scripts/bump-version.py "${BUMP_ARGS[@]}"

# Keep Cargo.lock in sync with bumped internal workspace crate versions
if command -v cargo >/dev/null 2>&1; then
  cargo metadata --format-version 1 >/dev/null
  (cd linux && cargo metadata --format-version 1 >/dev/null)
fi

NOTES_TMP="$(mktemp "${TMPDIR:-/tmp}/qrybase-notes-XXXXXX.md")"
trap 'rm -f "${NOTES_TMP}"' EXIT

python3 scripts/release-notes.py \
  --version "${NEXT_VERSION}" \
  --update-changelog CHANGELOG.md \
  --no-header \
  --output "${NOTES_TMP}"

git add \
  Cargo.toml Cargo.lock \
  linux/crates/app/Cargo.toml linux/Cargo.lock linux/crates/app/src/main.rs \
  windows/QryBase.App/QryBase.App.csproj \
  windows/QryBase.App/Package.appxmanifest \
  windows/QryBase.App/MainWindow.xaml.cs \
  apple/Scripts/bundle-macos-app.sh \
  scripts/build-releases.sh \
  CHANGELOG.md
if [[ "${SKIP_WEB}" != "1" ]]; then
  git add web/index.html web/agents.html web/llms.txt
fi

git commit -m "chore(release): ${NEXT_TAG}"
git tag -a "${NEXT_TAG}" -F "${NOTES_TMP}"

echo ""
echo "Created commit and annotated tag ${NEXT_TAG}:"
cat "${NOTES_TMP}"

if [[ "${DO_PUSH}" == "1" ]]; then
  echo "Pushing main and ${NEXT_TAG} to origin..."
  git push origin main "${NEXT_TAG}"
  echo "GitHub Actions 'Release — Build & Publish Artifacts' will now build & publish ${NEXT_TAG}."
else
  echo "Dry local release ready. Push to publish:"
  echo "  git push origin main ${NEXT_TAG}"
fi
