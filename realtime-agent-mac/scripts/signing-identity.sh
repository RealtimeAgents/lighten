#!/bin/sh
# Print the SHA-1 of the code signing identity scripts/sign.sh signs with, in a keychain of its own
# that is made on first use: a self-signed one for local builds, or, with RA_SIGN_DIR, a Developer
# ID. `signing-identity.sh keychain` prints which keychain that is.
#
# macOS ties the Screen Recording, Accessibility and Microphone grants to an app's signature. An
# ad-hoc signature changes with every build, so each rebuild would drop the grants. Signed with a
# fixed certificate, the grants follow "bundle identifier + certificate" and survive rebuilds.
#
# The identity lives in its own keychain, not the login keychain, and never leaves this Mac. Its
# password is in a file only this user can read. It is not a Developer ID: builds signed with it
# run only here. Remove it with:
#   security delete-keychain ~/Library/Keychains/realtime-agent-signing.keychain-db
#   rm "$HOME/Library/Application Support/Lighten/signing-keychain.pass"
#
# RA_SIGN_DIR is a folder outside the repository with a Developer ID Application certificate and
# Apple's intermediate certificate for it (https://www.apple.com/certificateauthority/), both .cer,
# and the private key, .key. They are only read. Their keychain, realtime-agent-developer-id, is
# made because the login keychain is locked where nobody has logged in at the screen, as over ssh.
# It must be in ~/Library/Keychains: codesign builds no chain from one elsewhere. For a renewed
# certificate remove it and developer-id-keychain.pass as above.
set -eu

SUPPORT="$HOME/Library/Application Support/Lighten"
if [ -n "${RA_SIGN_DIR:-}" ]; then
  NAME="Developer ID Application"
  KC="$HOME/Library/Keychains/realtime-agent-developer-id.keychain-db"
  PASSFILE="$SUPPORT/developer-id-keychain.pass"
else
  NAME="Realtime Agent Local Signing"
  KC="$HOME/Library/Keychains/realtime-agent-signing.keychain-db"
  PASSFILE="$SUPPORT/signing-keychain.pass"
fi
if [ "${1:-}" = keychain ]; then echo "$KC"; exit 0; fi

identity() { security find-certificate -c "$NAME" -Z "$KC" 2>/dev/null | awk '/SHA-1/{print $3; exit}'; }

if [ -f "$KC" ] && [ -f "$PASSFILE" ]; then
  security unlock-keychain -p "$(cat "$PASSFILE")" "$KC"
  id="$(identity)"
  if [ -n "$id" ]; then echo "$id"; exit 0; fi
fi
[ ! -f "$KC" ] || { echo "error: $KC exists but its password file or identity is missing; delete it to start over" >&2; exit 1; }

mkdir -p "$SUPPORT"
( umask 077; openssl rand -hex 24 > "$PASSFILE" )
KCPASS="$(cat "$PASSFILE")"
security create-keychain -p "$KCPASS" "$KC"
security set-keychain-settings "$KC"  # no auto-lock timeout
security unlock-keychain -p "$KCPASS" "$KC"
if [ -n "${RA_SIGN_DIR:-}" ]; then
  for file in "$RA_SIGN_DIR"/*.cer "$RA_SIGN_DIR"/*.key; do
    security import "$file" -k "$KC" -T /usr/bin/codesign >/dev/null
  done
else
  WORK="$(mktemp -d)"
  trap 'rm -rf "$WORK"' EXIT
  cat > "$WORK/cs.cnf" <<CNF
[req]
distinguished_name=dn
x509_extensions=ext
prompt=no
[dn]
CN=$NAME
[ext]
basicConstraints=critical,CA:false
keyUsage=critical,digitalSignature
extendedKeyUsage=critical,codeSigning
CNF
  openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -config "$WORK/cs.cnf" \
    -keyout "$WORK/key.pem" -out "$WORK/cert.pem" 2>/dev/null
  P12PASS="$(openssl rand -hex 16)"
  # OpenSSL 3 needs -legacy for a PKCS#12 that `security import` can read; LibreSSL has no such flag.
  openssl pkcs12 -export -legacy -inkey "$WORK/key.pem" -in "$WORK/cert.pem" -name "$NAME" \
      -out "$WORK/id.p12" -passout "pass:$P12PASS" 2>/dev/null \
    || openssl pkcs12 -export -inkey "$WORK/key.pem" -in "$WORK/cert.pem" -name "$NAME" \
      -out "$WORK/id.p12" -passout "pass:$P12PASS"
  security import "$WORK/id.p12" -k "$KC" -P "$P12PASS" -T /usr/bin/codesign >/dev/null
fi
# Let codesign use the key without a dialog.
security set-key-partition-list -S apple-tool:,apple: -s -k "$KCPASS" "$KC" >/dev/null
echo "    put the signing identity \"$NAME\" in $KC" >&2
identity
