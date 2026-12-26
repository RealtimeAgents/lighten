#!/bin/sh
# Sign a built app, or a disk image, and check the signature.
#   scripts/sign.sh "Lighten.app"
# With RA_SIGN_ID="Developer ID Application: Name (TEAMID)", an identity in the login keychain, or
# RA_SIGN_DIR, a folder with a Developer ID's files (scripts/signing-identity.sh), it signs with
# that, with the hardened runtime and a secure timestamp, as Apple's notarization wants it
# (scripts/package.sh). Without either it signs with this Mac's local identity.
set -eu
WHAT="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
cd "$(dirname "$0")/.."

# The user's keychain search list, one path per line, without the quotes `security` prints.
keychains() { security list-keychains -d user | sed -e 's/^[[:space:]]*"//' -e 's/"[[:space:]]*$//'; }
set_keychains() { tr '\n' '\0' | xargs -0 security list-keychains -d user -s; }

# From here on "$@" is what codesign is told.
if [ -n "${RA_SIGN_ID:-}" ]; then
  set -- --force --sign "$RA_SIGN_ID"
else
  # Read before signing-identity.sh: creating its keychain adds it to the list.
  OLD_KCS="$(keychains)"
  trap 'printf "%s\n" "$OLD_KCS" | set_keychains' EXIT
  SIGN_ID="$(scripts/signing-identity.sh)"
  KC="$(scripts/signing-identity.sh keychain)"
  # codesign only finds identities on the search list, so the signing keychain joins it while this
  # script runs; the trap puts the list back.
  printf '%s\n%s\n' "$OLD_KCS" "$KC" | set_keychains
  set -- --force --sign "$SIGN_ID" --keychain "$KC"
fi
HARDENED="${RA_SIGN_ID:-}${RA_SIGN_DIR:-}"
[ -z "$HARDENED" ] || set -- "$@" --options runtime --timestamp

if [ -d "$WHAT" ]; then
  BUNDLE_ID="$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$WHAT/Contents/Info.plist")"
  # The policy engine and the command first: code inside a bundle is signed before the bundle. They
  # get none of the app's entitlements: with the hardened runtime they run with none at all.
  codesign "$@" --identifier "$BUNDLE_ID.policy-engine" "$WHAT/Contents/MacOS/ra-policy-engine"
  codesign "$@" --identifier "$BUNDLE_ID.command" "$WHAT/Contents/MacOS/lighten"
  # The hardened runtime keeps from an app what it does not claim: the file says what this one needs.
  [ -z "$HARDENED" ] || set -- "$@" --entitlements Resources/RealtimeAgent.entitlements
  codesign "$@" --identifier "$BUNDLE_ID" "$WHAT"
else
  codesign "$@" "$WHAT"
fi
codesign --verify --deep --strict "$WHAT"
codesign -d -r- "$WHAT" 2>&1 | grep designated
