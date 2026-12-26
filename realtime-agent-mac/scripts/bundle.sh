#!/bin/sh
# Build the Rust library and the app, put the app in ~/Applications and sign it with the local
# signing identity.
#   scripts/bundle.sh          build and sign
#   scripts/bundle.sh --open   and start it
# The version is what ../VERSION says, and the build number is HEAD's commit count, or RA_BUILD. A copy
# without its git history can also be given the commit as RA_COMMIT: the records of a run name it.
# The setup's and Settings' pages, and what connects Claude Code and Codex, are built with npm, which must
# be on PATH.
# It is signed by scripts/sign.sh, with a Developer ID when RA_SIGN_ID or RA_SIGN_DIR names one.
# Without one the local identity signs: macOS then knows each build only by its own hash, and asks
# again for the keychain's model key after every new build.
# The Rust workspace pins its toolchain and rustup fetches it; RUSTUP_TOOLCHAIN=stable builds with
# the one installed. CARGO_BUILD_JOBS limits how many cores the first build takes.
# RA_PACKAGE is the folder of a Swift package that depends on this one and whose own product RealtimeAgent
# goes into the bundle in place of the app's, everything else being the same.
# RA_ARCH=x86_64 on a Mac with Apple silicon builds the app for Intel Macs, and arm64 the other way
# round (`rustup target add x86_64-apple-darwin` once before).
set -eu
cd "$(dirname "$0")/.."

BUNDLE_ID="io.github.realtimeagents.agent"
# The oldest macOS it runs on (Package.swift says it too).
export MACOSX_DEPLOYMENT_TARGET=13.0
# Where the two builds leave what they made: for another kind of Mac than this one each has a
# folder of its own.
ARCH="${RA_ARCH:-$(uname -m)}"
RUST_OUT=../realtime-agent-core/target/release
PACKAGE="${RA_PACKAGE:-.}"
SWIFT_OUT="$PACKAGE/.build/release"
CARGO_FOR=""
SWIFT_FOR=""
if [ "$ARCH" != "$(uname -m)" ]; then
  TRIPLE="$(printf '%s' "$ARCH" | sed 's/^arm64$/aarch64/')-apple-darwin"
  RUST_OUT="../realtime-agent-core/target/$TRIPLE/release"
  SWIFT_OUT="$PACKAGE/.build/$ARCH-apple-macosx/release"
  CARGO_FOR="--target $TRIPLE"
  SWIFT_FOR="--arch $ARCH"
  export RA_EMBED_LIB="target/$TRIPLE/release"
fi
# Another package may look into the app's modules (`@testable import`).
if [ -n "${RA_PACKAGE:-}" ]; then SWIFT_FOR="$SWIFT_FOR -Xswiftc -enable-testing"; fi
# RA_APP installs a second copy under another name, so two builds can be tried side by side.
APP="${RA_APP:-$HOME/Applications/Lighten.app}"
# A copy without its git history (one synced to the Mac to build) is given the build number as RA_BUILD;
# without that it is 0.
VERSION="$(cat ../VERSION)"
BUILD="${RA_BUILD:-$(git rev-list --count HEAD 2>/dev/null || echo 0)}"

# Runs a build: its last lines when it works, all it said and an end to this script when not, so
# that a build that failed never leaves the previous one to be bundled in its place.
quietly() {
  log="$(mktemp)"
  if "$@" >"$log" 2>&1; then
    tail -3 "$log"
    rm -f "$log"
  else
    cat "$log"
    rm -f "$log"
    exit 1
  fi
}

. ../realtime-agent-core/tools/no-paths.sh
export RUSTFLAGS="${RUSTFLAGS:-} $NO_PATHS"

# CARGO_FOR and SWIFT_FOR are nothing or a few words.
# shellcheck disable=SC2086
# The gate, the core and the models: a static library the app links (Package.swift names the
# place). Its C parts are compiled for the system the app says it runs on (Info.plist below), not
# for the newest one the installed SDK knows.
# The speech engine in it is built from a patched copy of its crate, which loads its Metal kernels
# compiled (ENGINE/ggml-metal.metallib, into Resources below) in place of compiling them when the
# first model loads: scripts/speech-engine.sh makes both.
ENGINE="$(scripts/speech-engine.sh)"
(cd ../realtime-agent-core && PATH="$HOME/.cargo/bin:$PATH" \
  quietly cargo build --release $CARGO_FOR -p ra-library --config "paths=[\"$ENGINE/transcribe-cpp-sys\"]")
# The program a policy's JavaScript runs in, a process of its own that the system restricts
# (crates/policy/src/helper.rs). It goes beside the app's own program, where the core looks.
(cd ../realtime-agent-core && PATH="$HOME/.cargo/bin:$PATH" \
  quietly cargo build --release $CARGO_FOR -p ra-policy --bin ra-policy-engine)
# The command `lighten` for the terminal (crates/cli), beside the app's own program too: it
# finds the app it came with by where it is.
(cd ../realtime-agent-core && PATH="$HOME/.cargo/bin:$PATH" \
  quietly cargo build --release $CARGO_FOR -p ra-cli)

# The first-run setup's and Settings' pages (../realtime-agent-ui), built with npm into its dist/, which go into
# the app's Resources/setup below. Its packages are installed again only when the lockfile is newer.
(cd ../realtime-agent-ui && {
  if [ ! -f node_modules/.package-lock.json ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
    quietly npm ci
  fi
  quietly npm run build
})

# What connects Claude Code and Codex to the app, one file each, into Resources/connectors below. Without
# what is optional their packages' own copies of the two stay out: it works with the user's.
CONNECTORS=../realtime-agent-core/crates/cli-agent/connectors
(cd "$CONNECTORS" && {
  if [ ! -f node_modules/.package-lock.json ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
    quietly npm ci --omit=optional
  fi
  quietly npm run build
})

# The Swift build does not know the library as an input: without its product it links again.
LIB="$RUST_OUT/libra_library.a"
if [ "$LIB" -nt "$SWIFT_OUT/RealtimeAgent" ]; then rm -f "$SWIFT_OUT/RealtimeAgent"; fi
# shellcheck disable=SC2086
quietly swift build -c release --package-path "$PACKAGE" --product RealtimeAgent $SWIFT_FOR

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$SWIFT_OUT/RealtimeAgent" "$APP/Contents/MacOS/RealtimeAgent"
cp "$RUST_OUT/ra-policy-engine" "$APP/Contents/MacOS/ra-policy-engine"
cp "$RUST_OUT/lighten" "$APP/Contents/MacOS/lighten"
# Without what is for a debugger alone, which names the files on this Mac that they were linked from.
strip -S "$APP/Contents/MacOS/"*
# ../realtime-agent-ui/src/brand/make.py makes it.
cp Resources/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cp -R ../realtime-agent-ui/dist "$APP/Contents/Resources/setup"
cp -R "$CONNECTORS/dist" "$APP/Contents/Resources/connectors"
# The teams that come with the app as examples: Settings adds one at a click (crates/shell/src/examples.rs).
mkdir -p "$APP/Contents/Resources/examples"
cp ../realtime-agent-core/examples/python/teams/*.py "$APP/Contents/Resources/examples/"
# Not there when the build machine has no Metal compiler: the engine then compiles its kernels.
if [ -f "$ENGINE/ggml-metal.metallib" ]; then
  cp "$ENGINE/ggml-metal.metallib" "$APP/Contents/Resources/ggml-metal.metallib"
fi
# The avatar's Live2D files: Live2D's Cubism Core and the whale-girl. They are in live2d/
# (vendor/live2dcubismcore.min.js, models/whale/), or in another folder laid out so, which RA_LIVE2D
# names, and go into Resources/live2d (Sources/App/Live2D.swift), unchanged; the model has its
# CREDITS.md with it. Without them the avatar is Bolt, whom the page draws itself: RA_LIVE2D=/nowhere
# makes such a build.
LIVE2D="${RA_LIVE2D:-live2d}"
if [ -f "$LIVE2D/vendor/live2dcubismcore.min.js" ] && [ -f "$LIVE2D/models/whale/CREDITS.md" ]; then
  mkdir -p "$APP/Contents/Resources/live2d"
  cp "$LIVE2D/vendor/live2dcubismcore.min.js" "$APP/Contents/Resources/live2d/live2dcubismcore.min.js"
  cp -R "$LIVE2D/models/whale" "$APP/Contents/Resources/live2d/model"
  echo "the avatar's Live2D files from $LIVE2D"
else
  echo "no Live2D files in $LIVE2D: the avatar of this build is Bolt"
fi
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleName</key><string>Lighten</string>
  <key>CFBundleDisplayName</key><string>Lighten</string>
  <key>CFBundleExecutable</key><string>RealtimeAgent</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$BUILD</string>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSBonjourServices</key><array><string>_realtime-agent._tcp</string></array>
</dict>
</plist>
PLIST
# What macOS says in its own windows as it asks for a permission. It takes the words from the app: in
# English from Info.plist, in the language of the system from a folder of that language.
say_why() {
  plutil -insert "$1" -string "$(plutil -extract "system_asks.$2" raw -o - "$3")" "$4"
}
say_all() {
  say_why NSMicrophoneUsageDescription microphone "$1" "$2"
  say_why NSLocalNetworkUsageDescription local_network "$1" "$2"
  say_why NSSpeechRecognitionUsageDescription speech_recognition "$1" "$2"
}
say_all ../realtime-agent-core/crates/words/locales/en.json "$APP/Contents/Info.plist"
for words in ../realtime-agent-core/crates/words/locales/*.json; do
  language="$(basename "$words" .json)"
  if [ "$language" = notes ]; then continue; fi
  mkdir -p "$APP/Contents/Resources/$language.lproj"
  plutil -create xml1 "$APP/Contents/Resources/$language.lproj/InfoPlist.strings"
  say_all "$words" "$APP/Contents/Resources/$language.lproj/InfoPlist.strings"
done

scripts/sign.sh "$APP"
echo "built $APP, version $VERSION ($BUILD)"

if [ "${1:-}" = "--open" ]; then open "$APP"; fi
