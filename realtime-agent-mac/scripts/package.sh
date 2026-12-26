#!/bin/sh
# Make the disk image dist/Lighten-<version>-<kind of Mac>.dmg: the app and a link to
# /Applications to drag it onto. The installed app is left as it is.
#   scripts/package.sh                         builds the app, for this Mac's processor or RA_ARCH's
#   scripts/package.sh "…/Lighten.app"  takes a copy of one that is built, here or elsewhere
# RA_DIST, an absolute path, puts the image in another folder. docs/install/mac.md says what an
# image signed only with the local identity means for the people who get it.
#
# RA_RELEASE, an absolute path, names a file that makes it a release, which any Mac opens: signed
# with a Developer ID, notarized by Apple and stapled. It is kept outside the repository and holds
# lines for the shell:
#   RA_SIGN_DIR=…         or RA_SIGN_ID=…, the Developer ID (scripts/sign.sh)
#   RA_NOTARY_KEY=…       an App Store Connect API key's file (AuthKey_….p8),
#   RA_NOTARY_KEY_ID=…    its id
#   RA_NOTARY_ISSUER=…    and its issuer
# The same names in the environment do without the file.
set -eu
[ $# -eq 0 ] || BUILT="$(cd "$1" && pwd)"
cd "$(dirname "$0")/.."
if [ -n "${RA_RELEASE:-}" ]; then
  set -a
  # shellcheck disable=SC1090
  . "$RA_RELEASE"
  set +a
fi

DIST="${RA_DIST:-$PWD/dist}"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
# The folder becomes the image's top level; mktemp makes it readable by its owner only.
chmod 755 "$STAGE"
APP="$STAGE/Lighten.app"

# Has Apple look at $1, an archive or an image, and puts the ticket for it on $2. Without a ticket
# (Apple refused it, and `xcrun notarytool log <id>` with the same key says why) the stapler fails.
notarize() {
  xcrun notarytool submit "$1" --key "$RA_NOTARY_KEY" --key-id "$RA_NOTARY_KEY_ID" \
    --issuer "$RA_NOTARY_ISSUER" --wait --timeout 30m
  xcrun stapler staple "$2"
}

if [ -n "${BUILT:-}" ]; then
  ditto "$BUILT" "$APP"
  scripts/sign.sh "$APP"
else
  # An image is handed to other people, so its build number must name a commit: bundle.sh takes it from
  # git, or from RA_BUILD in a copy without its git history.
  [ -n "${RA_BUILD:-}" ] || git rev-parse HEAD >/dev/null 2>&1 || {
    echo "error: no build number: run this in a git checkout, or set RA_BUILD (HEAD's commit count)" >&2
    exit 1
  }
  RA_APP="$APP" scripts/bundle.sh
fi
# The app gets a ticket of its own too: copied out of the image, it opens without the network.
if [ -n "${RA_NOTARY_KEY:-}" ]; then
  ditto -c -k --keepParent "$APP" "$STAGE/app.zip"
  notarize "$STAGE/app.zip" "$APP"
  rm "$STAGE/app.zip"
  spctl --assess --type execute -vv "$APP"
fi

VERSION="$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$APP/Contents/Info.plist")"
case "$(lipo -archs "$APP/Contents/MacOS/RealtimeAgent")" in
  arm64) KIND="Apple silicon" ;;
  x86_64) KIND="Intel" ;;
esac
ln -s /Applications "$STAGE/Applications"
mkdir -p "$DIST"
IMAGE="$DIST/Lighten-$VERSION-$KIND.dmg"
hdiutil create -quiet -ov -fs HFS+ -format UDZO -volname "Lighten $VERSION" -srcfolder "$STAGE" "$IMAGE"
if [ -n "${RA_NOTARY_KEY:-}" ]; then
  scripts/sign.sh "$IMAGE"
  notarize "$IMAGE" "$IMAGE"
  spctl --assess --type open --context context:primary-signature -vv "$IMAGE"
fi
echo "made $IMAGE"
