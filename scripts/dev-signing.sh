#!/usr/bin/env bash
# Create (once) a self-signed code-signing identity for goKeys builds.
#
# Why: macOS binds a TCC grant (Accessibility, Input Monitoring) to the code
# signature. An ad-hoc signature is the hash of the binary, so every rebuild is
# a new app as far as TCC is concerned: the switch stays ON and the tap dies
# with "stale entry". A stable identity keeps one grant across rebuilds.
#
# The certificate is not a Developer ID and cannot notarize.
#
# Usage:  scripts/dev-signing.sh            # an identity for builds on this Mac
#         scripts/dev-signing.sh --remove   # delete it again
#         scripts/dev-signing.sh --release  # the identity published builds use,
#                                           # with a backup in ~/goKeys-signing
#         scripts/dev-signing.sh --upload   # give that backup to GitHub Actions
set -euo pipefail

IDENTITY="VieKeys Dev"
KEYCHAIN="${HOME}/Library/Keychains/login.keychain-db"
BACKUP="${HOME}/goKeys-signing"
REPO_SLUG="centopw/gokeys"
export P12_PASSWORD=gokeys
RELEASE=0

case "${1:-}" in
  "") ;;
  --remove)
    security delete-identity -c "$IDENTITY" 2>/dev/null || true
    echo "removed identity: $IDENTITY"
    exit 0 ;;
  --release)
    RELEASE=1
    IDENTITY="goKeys Release"
    P12_PASSWORD="$(openssl rand -hex 24)" ;;
  --upload)
    for file in goKeys-release.p12 password.txt; do
      [ -s "$BACKUP/$file" ] || { echo "missing $BACKUP/$file: run --release first" >&2; exit 1; }
    done
    # Only a v* tag may read the key: not a branch, not a pull request.
    gh api -X PUT "repos/$REPO_SLUG/environments/release" \
      -F 'deployment_branch_policy[protected_branches]=false' \
      -F 'deployment_branch_policy[custom_branch_policies]=true' >/dev/null
    policies="repos/$REPO_SLUG/environments/release/deployment-branch-policies"
    if ! gh api "$policies" -q '.branch_policies[] | select(.type == "tag") | .name' | grep -qxF 'v*'; then
      gh api -X POST "$policies" -f name='v*' -f type=tag >/dev/null
    fi
    base64 < "$BACKUP/goKeys-release.p12" | gh secret set MACOS_SIGN_P12 --env release -R "$REPO_SLUG"
    gh secret set MACOS_SIGN_PASSWORD --env release -R "$REPO_SLUG" < "$BACKUP/password.txt"
    gh secret list --env release -R "$REPO_SLUG"
    exit 0 ;;
  *) echo "unknown option: $1" >&2; exit 2 ;;
esac

# Not `find-identity -v`: a self-signed identity is never "valid" there, and a
# second one with the same name would make codesign refuse both.
if security find-certificate -c "$IDENTITY" "$KEYCHAIN" >/dev/null 2>&1; then
  if [ "$RELEASE" = 1 ] && [ ! -s "$BACKUP/goKeys-release.p12" ]; then
    echo "$IDENTITY is in the keychain but its backup is not in $BACKUP." >&2
    echo "Put the backup from your password manager there, or export the identity from" >&2
    echo "Keychain Access as goKeys-release.p12 with its password in password.txt." >&2
    exit 1
  fi
  echo "identity already present: $IDENTITY"
  exit 0
fi
if [ "$RELEASE" = 1 ] && [ -e "$BACKUP" ]; then
  echo "$BACKUP already exists: import that backup instead of making a new certificate," >&2
  echo "or everyone has to give the permission again. Nothing was changed." >&2
  exit 1
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

openssl req -x509 -newkey rsa:2048 -nodes \
  -keyout "$WORK/key.pem" -out "$WORK/cert.pem" -days 3650 \
  -subj "/CN=${IDENTITY}/O=goKeys/C=VN" \
  -addext "keyUsage=critical,digitalSignature" \
  -addext "extendedKeyUsage=critical,codeSigning" >/dev/null 2>&1

# macOS `security` cannot read OpenSSL 3's default PKCS#12 crypto (AES-256 +
# SHA-256 MAC): the import fails with "MAC verification failed". The legacy
# ciphers are the ones Keychain accepts.
openssl pkcs12 -export -legacy -inkey "$WORK/key.pem" -in "$WORK/cert.pem" \
  -out "$WORK/identity.p12" -passout env:P12_PASSWORD -name "$IDENTITY" >/dev/null 2>&1 \
  || openssl pkcs12 -export -inkey "$WORK/key.pem" -in "$WORK/cert.pem" \
     -certpbe PBE-SHA1-3DES -keypbe PBE-SHA1-3DES -macalg sha1 \
     -out "$WORK/identity.p12" -passout env:P12_PASSWORD -name "$IDENTITY" >/dev/null 2>&1

# The backup comes first: a key that is only in the keychain is one lost Mac
# away from every user giving the permission again.
if [ "$RELEASE" = 1 ]; then
  (umask 077 && mkdir "$BACKUP" && cp "$WORK/identity.p12" "$BACKUP/goKeys-release.p12" \
    && printf '%s' "$P12_PASSWORD" > "$BACKUP/password.txt")
fi

security import "$WORK/identity.p12" -k "$KEYCHAIN" -P "$P12_PASSWORD" \
  -T /usr/bin/codesign -T /usr/bin/security >/dev/null

# The trust setting is deliberately skipped: it needs an administrator prompt
# and it is not what keeps the grant alive. TCC matches the designated
# requirement, which becomes "identifier ... and certificate root = H<cert>"
# once the app is signed with this identity — certificate-keyed, so a rebuild
# no longer looks like a different app. Gatekeeper may still ask once about an
# app it has not seen; that is a separate, one-time question.
# Let codesign use the key without prompting every time.
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "" "$KEYCHAIN" >/dev/null 2>&1 || true

# Sign something now, so macOS asks its one question while the person is here.
cp /usr/bin/true "$WORK/probe"
if ! codesign --force --sign "$IDENTITY" --timestamp=none "$WORK/probe"; then
  echo "the identity is in the keychain but cannot sign" >&2
  exit 1
fi
echo "identity ready: $IDENTITY"
echo "certificate: $(openssl x509 -in "$WORK/cert.pem" -noout -fingerprint -sha1 | sed 's/.*=//; s/://g' | tr 'A-F' 'a-f')"
if [ "$RELEASE" = 1 ]; then
  echo "backup: $BACKUP (keep a copy in your password manager, never in the repository)"
else
  echo "rebuilds now keep their permissions (scripts/install-macos.sh picks it up)"
fi
