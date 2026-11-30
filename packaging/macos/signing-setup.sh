#!/usr/bin/env bash
# CI only: put the publisher certificate (the one that signs the Windows
# packages) in a temporary keychain and let codesign use it. It is
# self-signed: the signature proves who built the app, but macOS does not
# know the issuer, so Gatekeeper still asks the user to allow the app. Only an
# Apple "Developer ID" certificate and notarization remove that.
set -euo pipefail

[ -n "${PFX_BASE64:-}" ] || { echo "::warning::no signing certificate: building unsigned"; exit 0; }
work=$(mktemp -d "${RUNNER_TEMP:?}/sign.XXXXXX")
trap 'rm -rf "$work"' EXIT
umask 077
printf '%s' "$PFX_BASE64" | base64 --decode > "$work/cert.pfx"
# the system openssl cannot read every modern PKCS#12 file
openssl="$(brew --prefix openssl@3)/bin/openssl"
"$openssl" pkcs12 -in "$work/cert.pfx" -passin env:PFX_PASSWORD -clcerts -nokeys -out "$work/cert.pem"
"$openssl" pkcs12 -in "$work/cert.pfx" -passin env:PFX_PASSWORD -nocerts -nodes |
  "$openssl" rsa -traditional -out "$work/key.pem"

keychain="$RUNNER_TEMP/firecanvas.keychain-db"
password=$(uuidgen)
security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$work/key.pem" -k "$keychain" -T /usr/bin/codesign
security import "$work/cert.pem" -k "$keychain" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" >/dev/null
security list-keychains -d user -s "$keychain" $(security list-keychains -d user | tr -d '"')
# trusted on this runner only, so that codesign accepts it
sudo security add-trusted-cert -d -r trustRoot -p codeSign -k /Library/Keychains/System.keychain "$work/cert.pem"

identity=$("$openssl" x509 -in "$work/cert.pem" -noout -fingerprint -sha1 | sed 's/.*=//; s/://g')
security find-identity -v -p codesigning "$keychain"
echo "APPLE_SIGNING_IDENTITY=$identity" >> "$GITHUB_ENV"
