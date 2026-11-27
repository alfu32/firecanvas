#!/usr/bin/env bash
# Build the FireCanvas script-host sidecar (DESIGN.md §5, D-005).
#
# The compiled binary cannot spawn Workers from Bun's virtual FS, so the
# distribution is: binary + src/ (runtime sources, incl. worker.ts) +
# node_modules/firecanvas (the `firecanvas` import shim) + tsconfig (JSX
# settings for hot-loaded scripts) — all self-contained under dist/.
set -euo pipefail
cd "$(dirname "$0")"

rm -rf dist
mkdir -p dist
cp -r src templates node_modules tsconfig.json package.json bunfig.toml PROTOCOL.md dist/
cd dist
bun build --compile src/host.ts --outfile firecanvas-script-host
echo "dist/firecanvas-script-host ready (ships with dist/src, dist/node_modules, dist/tsconfig.json)"
