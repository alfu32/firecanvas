#!/usr/bin/env bash
# Portable Linux tarball (Craft convention): <app>-<version>-linux-<arch>.tar.gz
#
# Layout inside the archive (D-023 packaged contract):
#   firecanvas              — the Tauri binary (release)
#   dist/                   — the compiled Bun script host + support tree
#     dist/firecanvas-script-host[.exe]
#     dist/src/, dist/node_modules/, dist/tsconfig.json, ...
#
# The launcher resolves `<exeDir>/dist/firecanvas-script-host` directly for
# this flavor ("packaged"), so the archive is fully self-contained and runs
# from any writable directory (its hot-load .work dir lands in dist/.work).
set -euo pipefail

BIN="" ; DIST="" ; VERSION_CLI="" ; ARCH=""
while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN="$2"; shift 2 ;;
    --dist) DIST="$2"; shift 2 ;;
    --version) VERSION_CLI="$2"; shift 2 ;;
    --arch) ARCH="$2"; shift 2 ;;
    *) echo "unknown arg: $1" >&2; exit 2 ;;
  esac
done
[ -x "$BIN" ] || { echo "package.sh: --bin must be an executable file: $BIN" >&2; exit 2; }
[ -f "$DIST/firecanvas-script-host" ] || [ -f "$DIST/firecanvas-script-host.exe" ] || {
  echo "package.sh: --dist must contain the compiled sidecar: $DIST" >&2; exit 2; }

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"  # the repo root
. "$ROOT/packaging/env.sh"                  # APP_NAME/VERSION defaults
[ -n "$VERSION_CLI" ] && VERSION="$VERSION_CLI"

OUT_DIR="$ROOT/dist/release"
mkdir -p "$OUT_DIR"
STAGE="$OUT_DIR/${APP_NAME}-${VERSION}-linux-${ARCH}"
rm -rf "$STAGE"
mkdir -p "$STAGE"

cp "$BIN" "$STAGE/firecanvas"
cp -r "$DIST" "$STAGE/dist"
chmod +x "$STAGE/firecanvas" "$STAGE/dist/firecanvas-script-host" 2>/dev/null || true

TARBALL="$OUT_DIR/${APP_NAME}-${VERSION}-linux-${ARCH}.tar.gz"
tar -czf "$TARBALL" -C "$OUT_DIR" "$(basename "$STAGE")"
rm -rf "$STAGE"
echo "packaged: $TARBALL"
