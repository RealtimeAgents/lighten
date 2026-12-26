#!/bin/sh
# Builds the Linux app and makes dist/lighten_<version>_amd64.deb (Ubuntu 24.04 and later,
# Debian 13), and dist/lighten-<version>.tar.gz with the same files for other systems.
#   scripts/package.sh
# RA_DIST, an absolute path, puts them in another folder; CARGO_ARGS goes to cargo as it is; RA_VERSION is
# another version than ../VERSION says; with RA_PAGES_ARE_BUILT=1 the pages and the connectors are taken as
# they are, and with RA_BUILT the programs from that folder. Needed on
# the PATH: cargo, a C++ compiler, cmake, pkg-config, npm, dpkg-deb, and the packages with headers that
# docs/install/linux.md names. The programs run on systems as new as the one they were built on, or
# newer: build on the oldest one that is to run them.
set -eu
cd "$(dirname "$0")/.."

DIST="${RA_DIST:-$PWD/dist}"
RA_VERSION="${RA_VERSION:-$(cat ../VERSION)}"
export RA_VERSION

# What connects Claude Code and Codex, one file each. Without what is optional their packages' own copies
# of the two stay out: it works with the user's.
CONNECTORS=../realtime-agent-core/crates/cli-agent/connectors
if [ -z "${RA_PAGES_ARE_BUILT:-}" ]; then
  (cd ../realtime-agent-ui && npm ci --no-audit --no-fund && npm run build)
  (cd "$CONNECTORS" && npm ci --omit=optional --no-audit --no-fund && npm run build)
fi

. ../realtime-agent-core/tools/no-paths.sh
export RUSTFLAGS="${RUSTFLAGS:-} $NO_PATHS"
(
  cd ../realtime-agent-core
  # One after the other: together they would share the features that only one of them asks for.
  # shellcheck disable=SC2086
  cargo build --release ${CARGO_ARGS:-} -p realtime-agent-linux --features app
  # shellcheck disable=SC2086
  cargo build --release ${CARGO_ARGS:-} -p ra-policy --bin ra-policy-engine
)
BUILT="${RA_BUILT:-${CARGO_TARGET_DIR:-$PWD/../realtime-agent-core/target}/release}"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
USR="$STAGE/usr"
# The three programs look for each other beside themselves.
LIB="$USR/lib/lighten"
mkdir -p "$USR/bin" "$LIB" "$USR/share/applications" "$USR/share/doc/lighten"
for program in lighten-app ra-desktop ra-policy-engine; do
  install -m 755 -s "$BUILT/$program" "$LIB/$program"
done
ln -s ../lib/lighten/lighten-app "$USR/bin/lighten-app"
ln -s ../lib/lighten/ra-desktop "$USR/bin/ra-desktop"
cp -R ../realtime-agent-ui/dist "$LIB/pages"
cp -R "$CONNECTORS/dist" "$LIB/connectors"
# The teams that Settings adds at a click (realtime-agent-core/crates/shell/src/examples.rs).
mkdir "$LIB/examples"
cp ../realtime-agent-core/examples/python/teams/*.py "$LIB/examples/"
install -m 644 resources/lighten.desktop "$USR/share/applications/"
for side in 128 256; do
  icons="$USR/share/icons/hicolor/${side}x${side}/apps"
  mkdir -p "$icons"
  install -m 644 "resources/lighten-$side.png" "$icons/lighten.png"
done
install -m 644 ../docs/install/linux.md "$USR/share/doc/lighten/INSTALL.md"
# It leads to this one.
install -m 644 ../docs/install/files.md "$USR/share/doc/lighten/"
# What others may read and nobody else may write, whatever this shell's umask is.
chmod -R u=rwX,go=rX "$STAGE"

mkdir -p "$DIST"
TAR="$DIST/lighten-$RA_VERSION.tar.gz"
tar --owner=0 --group=0 -C "$STAGE" -czf "$TAR" usr
echo "made $TAR"

mkdir "$STAGE/DEBIAN"
cat > "$STAGE/DEBIAN/control" <<CONTROL
Package: lighten
Version: $RA_VERSION
Architecture: amd64
Maintainer: Lighten
Section: utils
Priority: optional
Installed-Size: $(du -sk "$USR" | cut -f1)
Depends: libc6 (>= 2.39), libgtk-3-0t64 | libgtk-3-0, libwebkit2gtk-4.1-0, libasound2t64 | libasound2, libglib2.0-bin, xdg-utils, at-spi2-core
Recommends: gnome-keyring | kwalletmanager
Suggests: python3
Description: a desktop agent that sees the screen and uses the mouse and keyboard
 Give it a task by typing or talking; a language model of your choice does it on
 your own desktop. For sessions on X11 (Xorg).
CONTROL
DEB="$DIST/lighten_${RA_VERSION}_amd64.deb"
rm -f "$DEB"
dpkg-deb --root-owner-group -Zxz --build "$STAGE" "$DEB" > /dev/null
echo "made $DEB"
