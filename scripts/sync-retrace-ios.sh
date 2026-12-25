#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
DEFAULT_SOURCE_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

VERSION_ARG=""
CHECKSUM_ARG=""
CHECKSUM_FILE=""
SOURCE_DIR="$DEFAULT_SOURCE_DIR"
TARGET_DIR=""
DRY_RUN=0

usage() {
  cat <<'EOF'
Usage: sync-retrace-ios.sh --version <VER> (--checksum <SHA256> | --checksum-file <PATH>) --target <DIR> [OPTIONS]

Synchronize iOS Swift Package sources, tests, and Package.swift binaryTarget
metadata from the retrace monorepo into a retrace-sdk/retrace-ios checkout.

Required arguments:
  --version <VER>          Release version (e.g. 0.1.2 or v0.1.2)
  --checksum <SHA256>      64-character SHA-256 hex digest of RetraceFFI-v<VER>.xcframework.zip
  --checksum-file <PATH>   Path to .sha256 file (or '-' for stdin); mutually exclusive with --checksum
  --target <DIR>           Path to target retrace-sdk/retrace-ios checkout

Optional arguments:
  --source <DIR>           Path to retrace monorepo root (default: parent of scripts/)
  --dry-run                Preview file sync and Package.swift changes without modifying --target
  -h, --help               Show this help message
EOF
}

die() {
  echo "error: $*" >&2
  exit 1
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --version)
      [ "$#" -ge 2 ] || die "--version requires a value"
      VERSION_ARG="$2"
      shift 2
      ;;
    --checksum)
      [ "$#" -ge 2 ] || die "--checksum requires a value"
      CHECKSUM_ARG="$2"
      shift 2
      ;;
    --checksum-file)
      [ "$#" -ge 2 ] || die "--checksum-file requires a value"
      CHECKSUM_FILE="$2"
      shift 2
      ;;
    --source)
      [ "$#" -ge 2 ] || die "--source requires a value"
      SOURCE_DIR="$2"
      shift 2
      ;;
    --target)
      [ "$#" -ge 2 ] || die "--target requires a value"
      TARGET_DIR="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "unknown argument: $1 (use --help for usage)"
      ;;
  esac
done

[ -n "$VERSION_ARG" ] || die "--version is required"
[ -n "$TARGET_DIR" ] || die "--target is required"

if [ -n "$CHECKSUM_ARG" ] && [ -n "$CHECKSUM_FILE" ]; then
  die "--checksum and --checksum-file are mutually exclusive"
fi
if [ -z "$CHECKSUM_ARG" ] && [ -z "$CHECKSUM_FILE" ]; then
  die "one of --checksum or --checksum-file is required"
fi

command -v rsync >/dev/null 2>&1 || die "rsync is required but not installed"
command -v python3 >/dev/null 2>&1 || die "python3 is required but not installed"

CLEAN_VERSION="${VERSION_ARG#v}"
if ! printf '%s' "$CLEAN_VERSION" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.+-]+)?$'; then
  die "invalid version format '$VERSION_ARG' (expected semver like 0.1.2 or v0.1.2)"
fi
TAG_VERSION="v${CLEAN_VERSION}"

if [ -n "$CHECKSUM_FILE" ]; then
  if [ "$CHECKSUM_FILE" = "-" ]; then
    RAW_CHECKSUM="$(awk 'NF { print $1; exit }')"
  else
    [ -r "$CHECKSUM_FILE" ] || die "checksum file is not readable: $CHECKSUM_FILE"
    RAW_CHECKSUM="$(awk 'NF { print $1; exit }' "$CHECKSUM_FILE")"
  fi
else
  RAW_CHECKSUM="$CHECKSUM_ARG"
fi

CHECKSUM="$(printf '%s' "$RAW_CHECKSUM" | tr '[:upper:]' '[:lower:]')"
if ! printf '%s' "$CHECKSUM" | grep -Eq '^[0-9a-f]{64}$'; then
  die "invalid SHA-256 checksum '$RAW_CHECKSUM' (expected 64 hexadecimal characters)"
fi

[ -d "$SOURCE_DIR" ] || die "source directory does not exist: $SOURCE_DIR"
[ -d "$TARGET_DIR" ] || die "target directory does not exist: $TARGET_DIR"

SOURCE_DIR="$(cd "$SOURCE_DIR" && pwd)"
TARGET_DIR="$(cd "$TARGET_DIR" && pwd)"

[ "$SOURCE_DIR" != "$TARGET_DIR" ] || die "--source and --target must be different directories"
[ -d "$SOURCE_DIR/ios/Sources/Retrace" ] || die "missing source directory: $SOURCE_DIR/ios/Sources/Retrace"
[ -d "$SOURCE_DIR/ios/Tests/RetraceTests" ] || die "missing source directory: $SOURCE_DIR/ios/Tests/RetraceTests"
[ -f "$TARGET_DIR/Package.swift" ] || die "missing target manifest: $TARGET_DIR/Package.swift"

EXPECTED_URL="https://github.com/retrace-sdk/retrace/releases/download/${TAG_VERSION}/RetraceFFI-${TAG_VERSION}.xcframework.zip"

TEMP_DIR=""
cleanup() {
  if [ -n "$TEMP_DIR" ] && [ -d "$TEMP_DIR" ]; then
    rm -rf "$TEMP_DIR"
  fi
}
trap cleanup EXIT

sync_dir() {
  local src="$1"
  local dst="$2"
  local label="$3"

  local rsync_opts=(
    -rlp
    --checksum
    --delete
    -v
    --exclude=.DS_Store
    --exclude=.build
    --exclude=.swiftpm
    --exclude=DerivedData
    --exclude=*.xcuserdata
    --exclude=*.swp
    --exclude=*~
  )

  if [ "$DRY_RUN" -eq 1 ]; then
    echo "[dry-run] Syncing ${label}:"
    if [ -d "$dst" ]; then
      rsync "${rsync_opts[@]}" --dry-run "${src}/" "${dst}/"
    else
      if [ -z "$TEMP_DIR" ]; then
        TEMP_DIR="$(mktemp -d)"
      fi
      local empty_dir="${TEMP_DIR}/empty"
      mkdir -p "$empty_dir"
      rsync "${rsync_opts[@]}" --dry-run "${src}/" "${empty_dir}/"
    fi
  else
    echo "Syncing ${label}:"
    mkdir -p "$dst"
    rsync "${rsync_opts[@]}" "${src}/" "${dst}/"
  fi
}

echo "Retrace iOS SwiftPM Sync"
echo "  Mode:     $([ "$DRY_RUN" -eq 1 ] && echo "dry-run" || echo "apply")"
echo "  Version:  ${CLEAN_VERSION} (release tag: ${TAG_VERSION})"
echo "  URL:      ${EXPECTED_URL}"
echo "  Checksum: ${CHECKSUM}"
echo "  Source:   ${SOURCE_DIR}"
echo "  Target:   ${TARGET_DIR}"

sync_dir "$SOURCE_DIR/ios/Sources/Retrace" "$TARGET_DIR/Sources/Retrace" "Sources/Retrace"
sync_dir "$SOURCE_DIR/ios/Tests/RetraceTests" "$TARGET_DIR/Tests/RetraceTests" "Tests/RetraceTests"

python3 - "$TARGET_DIR" "$CLEAN_VERSION" "$TAG_VERSION" "$EXPECTED_URL" "$CHECKSUM" "$DRY_RUN" <<'PY'
import difflib
import os
import re
import sys

target_dir, clean_version, tag_version, expected_url, checksum, dry_run_flag = sys.argv[1:]
dry_run = dry_run_flag == "1"

if not re.fullmatch(r"[0-9a-f]{64}", checksum):
    sys.exit(f"error: invalid checksum in updater: {checksum}")

package_path = os.path.join(target_dir, "Package.swift")
with open(package_path, "r", encoding="utf-8") as fh:
    original_pkg = fh.read()

binary_target_re = re.compile(
    r'(\.binaryTarget\s*\([^)]*?name:\s*"RetraceFFI"[^)]*?\))',
    re.DOTALL,
)
matches = list(binary_target_re.finditer(original_pkg))
if len(matches) != 1:
    sys.exit(
        f"error: expected exactly 1 .binaryTarget(name: \"RetraceFFI\", ...) in {package_path}, found {len(matches)}"
    )

block = matches[0].group(1)

url_re = re.compile(r'(url:\s*")([^"]*)(")')
checksum_re = re.compile(r'(checksum:\s*")([^"]*)(")')
path_re = re.compile(r'^([ \t]*)path:\s*"[^"]*"', re.MULTILINE)

if url_re.search(block) and checksum_re.search(block):
    updated_block, url_count = url_re.subn(rf'\g<1>{expected_url}\g<3>', block)
    updated_block, csum_count = checksum_re.subn(rf'\g<1>{checksum}\g<3>', updated_block)
    if url_count != 1 or csum_count != 1:
        sys.exit("error: expected exactly one url and one checksum inside RetraceFFI binaryTarget")
elif path_re.search(block):
    updated_block, path_count = path_re.subn(
        rf'\g<1>url: "{expected_url}",\n\g<1>checksum: "{checksum}"',
        block,
    )
    if path_count != 1:
        sys.exit("error: expected exactly one path inside RetraceFFI binaryTarget")
else:
    sys.exit("error: RetraceFFI binaryTarget must contain url+checksum or path")

if f'url: "{expected_url}"' not in updated_block or f'checksum: "{checksum}"' not in updated_block:
    sys.exit("error: post-update verification failed for Package.swift")

updated_pkg = (
    original_pkg[: matches[0].start(1)]
    + updated_block
    + original_pkg[matches[0].end(1) :]
)


def emit_diff(rel_name: str, old_text: str, new_text: str) -> None:
    prefix = "[dry-run] " if dry_run else ""
    if old_text == new_text:
        print(f"{prefix}{rel_name}: no changes")
        return
    diff = difflib.unified_diff(
        old_text.splitlines(keepends=True),
        new_text.splitlines(keepends=True),
        fromfile=f"a/{rel_name}",
        tofile=f"b/{rel_name}",
    )
    print(f"{prefix}{rel_name}:")
    sys.stdout.writelines(diff)


emit_diff("Package.swift", original_pkg, updated_pkg)
if not dry_run and updated_pkg != original_pkg:
    with open(package_path, "w", encoding="utf-8") as fh:
        fh.write(updated_pkg)

readme_path = os.path.join(target_dir, "README.md")
if os.path.isfile(readme_path):
    with open(readme_path, "r", encoding="utf-8") as fh:
        original_readme = fh.read()
    updated_readme = re.sub(
        r'(\.package\(url:\s*"https://github\.com/retrace-sdk/retrace-ios\.git",\s*from:\s*")[^"]+("\))',
        rf'\g<1>{clean_version}\g<2>',
        original_readme,
    )
    updated_readme = re.sub(
        r'RetraceFFI-v[0-9]+\.[0-9]+\.[0-9]+(?:[-.][0-9A-Za-z.+-]+)?\.xcframework\.zip',
        f'RetraceFFI-{tag_version}.xcframework.zip',
        updated_readme,
    )
    emit_diff("README.md", original_readme, updated_readme)
    if not dry_run and updated_readme != original_readme:
        with open(readme_path, "w", encoding="utf-8") as fh:
            fh.write(updated_readme)
PY

if [ "$DRY_RUN" -eq 1 ]; then
  echo "Dry-run complete. No files in ${TARGET_DIR} were modified."
else
  echo "Sync complete for ${TARGET_DIR}."
fi
