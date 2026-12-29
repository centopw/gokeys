#!/usr/bin/env bash
# Create (once) a self-signed code-signing identity for VieKeys builds.
#
# Why: macOS binds a TCC grant (Accessibility, Input Monitoring) to the code
# signature. An ad-hoc signature is the hash of the binary, so every rebuild is
# a new app as far as TCC is concerned: the switch stays ON and the tap dies
# with "stale entry". A stable identity keeps one grant across rebuilds.
#
# The certificate is a local development identity, trusted for code signing in
# the login keychain only. It is not a Developer ID and cannot notarize.
#
# Usage:  scripts/dev-signing.sh            # create the identity
#         scripts/dev-signing.sh --remove   # delete it again
set -euo pipefail

IDENTITY="VieKeys Dev"
KEYCHAIN="${HOME}/Library/Keychains/login.keychain-db"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

if [[ "${1:-}" == "--remove" ]]; then
  security delete-identity -c "$IDENTITY" 2>/dev/null || true
  echo "removed identity: $IDENTITY"
  exit 0
fi

if security find-identity -v -p codesigning | grep -q "$IDENTITY"; then
  echo "identity already present: $IDENTITY"
  exit 0
fi

openssl req -x509 -newkey rsa:2048 -nodes \
  -keyout "$WORK/key.pem" -out "$WORK/cert.pem" -days 3650 \
  -subj "/CN=${IDENTITY}/O=VieKeys/C=VN" \
  -addext "keyUsage=critical,digitalSignature" \
  -addext "extendedKeyUsage=critical,codeSigning" >/dev/null 2>&1

# macOS `security` cannot read OpenSSL 3's default PKCS#12 crypto (AES-256 +
# SHA-256 MAC): the import fails with "MAC verification failed". The legacy
# ciphers are the ones Keychain accepts.
openssl pkcs12 -export -legacy -inkey "$WORK/key.pem" -in "$WORK/cert.pem" \
  -out "$WORK/identity.p12" -passout pass:viekeys -name "$IDENTITY" >/dev/null 2>&1 \
  || openssl pkcs12 -export -inkey "$WORK/key.pem" -in "$WORK/cert.pem" \
     -certpbe PBE-SHA1-3DES -keypbe PBE-SHA1-3DES -macalg sha1 \
     -out "$WORK/identity.p12" -passout pass:viekeys -name "$IDENTITY" >/dev/null 2>&1

security import "$WORK/identity.p12" -k "$KEYCHAIN" -P viekeys \
  -T /usr/bin/codesign -T /usr/bin/security >/dev/null

# The trust setting is deliberately skipped: it needs an administrator prompt
# and it is not what keeps the grant alive. TCC matches the designated
# requirement, which becomes "identifier ... and certificate root = H<cert>"
# once the app is signed with this identity — certificate-keyed, so a rebuild
# no longer looks like a different app. Gatekeeper may still ask once about an
# app it has not seen; that is a separate, one-time question.
# Let codesign use the key without prompting every time.
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "" "$KEYCHAIN" >/dev/null 2>&1 || true

if security find-certificate -c "$IDENTITY" >/dev/null 2>&1; then
  echo "identity ready: $IDENTITY"
  echo "rebuilds now keep their permissions (scripts/install-ui-macos.sh picks it up)"
else
  echo "identity missing after import" >&2
  exit 1
fi
