#!/usr/bin/env bash
# CI only: the app inside the disk image is sealed and signed with the
# published certificate.
set -euo pipefail

dmg=$(ls target/universal-apple-darwin/release/bundle/dmg/*.dmg)
published=packaging/windows/firecanvas-publisher.cer
work=$(mktemp -d "${RUNNER_TEMP:?}/verify.XXXXXX")
# the image shows the license first: accept it
printf 'Y\n' | PAGER=cat hdiutil attach "$dmg" -nobrowse -readonly -mountpoint "$work/volume" >/dev/null
trap 'hdiutil detach "$work/volume" >/dev/null || true' EXIT
app="$work/volume/FireCanvas.app"
codesign --verify --deep --strict --verbose=2 "$app"
codesign --display --extract-certificates="$work/signer" "$app"
openssl="$(brew --prefix openssl@3)/bin/openssl"
form=PEM
head -c 11 "$published" | grep -q -- '-----BEGIN' || form=DER
expected=$("$openssl" x509 -inform "$form" -in "$published" -noout -fingerprint -sha256)
actual=$("$openssl" x509 -inform DER -in "$work/signer0" -noout -fingerprint -sha256)
[ "$expected" = "$actual" ] || { echo "signed with another certificate: $actual"; exit 1; }
echo "signed with the published certificate: $actual"
