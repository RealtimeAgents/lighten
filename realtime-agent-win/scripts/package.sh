#!/bin/sh
# Builds the Windows app on Linux and makes dist/Lighten-<version>.zip: one folder, to be
# unpacked anywhere.
#   scripts/package.sh
# RA_DIST, an absolute path, puts the zip in another folder. Needed on the PATH: cargo with the
# target x86_64-pc-windows-msvc, cargo-xwin (it fetches Microsoft's headers and libraries, under
# their licence), LLVM (clang-cl, lld-link, llvm-rc), cmake, ninja, npm and zip. The programs are
# not signed: docs/install/windows.md says what that means for the people who get them.
set -eu
cd "$(dirname "$0")/.."

DIST="${RA_DIST:-$PWD/dist}"
VERSION="$(cat ../VERSION)"
TARGET=x86_64-pc-windows-msvc
BUILT="${CARGO_TARGET_DIR:-$PWD/../realtime-agent-core/target}/$TARGET/release"

(cd ../realtime-agent-ui && npm ci --no-audit --no-fund && npm run build)
# What connects Claude Code and Codex, one file each. Without what is optional their packages' own copies
# of the two stay out: it works with the user's.
CONNECTORS=../realtime-agent-core/crates/cli-agent/connectors
(cd "$CONNECTORS" && npm ci --omit=optional --no-audit --no-fund && npm run build)

# Microsoft's C++ library goes into the programs, for a fresh Windows has none; the speech engine's
# own build has to be told so too.
. ../realtime-agent-core/tools/no-paths.sh
(
  cd ../realtime-agent-core
  export RA_VERSION="$VERSION"
  export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static $NO_PATHS"
  export TRANSCRIBE_CMAKE_ARGS="-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded"
  # One after the other: together they would share the features that only one of them asks for.
  cargo xwin build --release --target "$TARGET" -p realtime-agent-win
  cargo xwin build --release --target "$TARGET" -p ra-policy --bin ra-policy-engine
  cargo xwin build --release --target "$TARGET" -p ra-cli --bin lighten
)

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/Lighten"
mkdir "$APP"
cp "$BUILT/realtime-agent-app.exe" "$APP/Lighten.exe"
cp "$BUILT/ra-desktop.exe" "$BUILT/ra-policy-engine.exe" "$APP/"
# In a folder of its own: for Windows `lighten.exe` and `Lighten.exe` are one name
# (realtime-agent-core/crates/protocol/src/mcp.rs).
mkdir "$APP/bin"
cp "$BUILT/lighten.exe" "$APP/bin/"
cp -R ../realtime-agent-ui/dist "$APP/pages"
cp -R "$CONNECTORS/dist" "$APP/connectors"
# The teams that Settings adds at a click (realtime-agent-core/crates/shell/src/examples.rs).
mkdir "$APP/examples"
cp ../realtime-agent-core/examples/python/teams/*.py "$APP/examples/"
# The documents, which lead to each other, without the pictures of the README at the top.
cp -R ../docs "$APP/docs"
rm -r "$APP/docs/readme"

mkdir -p "$DIST"
ZIP="$DIST/Lighten-$VERSION.zip"
rm -f "$ZIP"
(cd "$STAGE" && zip -qr "$ZIP" "Lighten")
echo "made $ZIP"
