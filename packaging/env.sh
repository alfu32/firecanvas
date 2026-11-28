#!/usr/bin/env bash
# Shared release environment (ArtCraft Crafting-Apps convention, adapted).
# Sourced by packaging scripts; exports VERSION / BUILD_DATE / BUILD_SHA.
#
# VERSION source: src-tauri/tauri.conf.json (the app's single version
# location). An override via $FC_VERSION wins (CI version job).
set -euo pipefail

repo_root() {
  git rev-parse --show-toplevel 2>/dev/null || pwd
}

app_version() {
  if [ -n "${FC_VERSION:-}" ]; then
    echo "$FC_VERSION"
    return
  fi
  local root
  root="$(repo_root)"
  if command -v jq >/dev/null 2>&1; then
    jq -r .version "$root/src-tauri/tauri.conf.json"
  else
    sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$root/src-tauri/tauri.conf.json" | head -1
  fi
}

export VERSION="$(app_version)"
export BUILD_DATE="$(date -u +%Y-%m-%d)"
export BUILD_SHA="$(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
export APP_NAME="firecanvas"
export APP_TITLE="FireCanvas"
