#!/bin/sh
# Prepares what lets the speech engine (transcribe.cpp, ../realtime-agent-core/crates/speech) load
# its first model at once in an app that macOS has no shader cache for: a first install, or an
# app moved or renamed. Without it that load waits 23 to 26 s (M1 Pro) while the engine compiles
# its Metal kernels from source.
#
# In ../realtime-agent-core/target/speech-engine, whose path is the one line this prints:
#   transcribe-cpp-sys    the crate's sources as cargo downloaded them, with
#                         ../realtime-agent-core/patches/transcribe-cpp-sys-<version>-metal-library.patch
#                         applied: the engine then loads a compiled library when the app has one.
#                         A build takes the engine from there with
#                         cargo build --config 'paths=["<that folder>"]'; Cargo.lock stays as it is.
#   ggml-metal.metallib   the kernels of that same copy, compiled; for the app's Resources.
#                         Not made, with a line on stderr, when this Mac has no Metal compiler
#                         (it comes with Xcode, not with the Command Line Tools): the engine in
#                         an app without the file compiles its sources as before.
# Both are made again only when the patch is newer than they are.
set -eu
cd "$(dirname "$0")/../../realtime-agent-core"

# The engine's version, which crates/speech/Cargo.toml pins and the patch is for.
VERSION=0.6.0
PATCH="patches/transcribe-cpp-sys-$VERSION-metal-library.patch"
OUT="target/speech-engine"
COPY="$OUT/transcribe-cpp-sys"
LIBRARY="$OUT/ggml-metal.metallib"

if [ ! -f "$OUT/patched" ] || [ "$PATCH" -nt "$OUT/patched" ]; then
  # Where cargo keeps the crate: its answer for this Mac's packages, one JSON value per line.
  export PATH="$HOME/.cargo/bin:$PATH"
  SOURCE="$(cargo metadata --format-version 1 --filter-platform "$(rustc -vV | sed -n 's/^host: //p')" \
    | tr ',' '\n' | sed -n "s|^\"manifest_path\":\"\(.*/transcribe-cpp-sys-$VERSION\)/Cargo.toml\"\$|\1|p")"
  if [ -z "$SOURCE" ]; then
    echo "the workspace does not build transcribe-cpp-sys $VERSION, the version $PATCH is for" >&2
    exit 1
  fi
  rm -rf "$OUT"
  mkdir -p "$OUT"
  # With the files' times, so that cargo builds again only what the patch changed.
  cp -Rp "$SOURCE" "$COPY"
  patch -s -p1 -d "$COPY" < "$PATCH"
  touch "$OUT/patched"
fi

if [ ! -f "$LIBRARY" ]; then
  if ! xcrun -sdk macosx -f metal >/dev/null 2>&1; then
    # The Command Line Tools are the active developer directory, as on a Mac that builds with them.
    export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
  fi
  if xcrun -sdk macosx -f metal >/dev/null 2>&1; then
    METAL="$COPY/ggml/src/ggml-metal"
    mkdir -p "$OUT/air"
    # One library per kernel source, as the engine names them in its own list, each compiled as
    # the engine compiles it on an Apple GPU before the M5 (bfloat, no tensor API), for the
    # system the app says it runs on (bundle.sh); then all of them in one file.
    sed -n 's/^ *X([A-Z0-9_]*, *\([a-z0-9_]*\)).*/\1/p' "$METAL/ggml-metal-device.m" \
      | xargs -P "${CARGO_BUILD_JOBS:-4}" -I NAME xcrun -sdk macosx metal -O3 -mmacosx-version-min=13.0 \
        -DGGML_METAL_HAS_BF16 -I "$METAL" -I "$METAL/.." -c "$METAL/kernels/NAME.metal" -o "$OUT/air/NAME.air"
    xcrun -sdk macosx metallib "$OUT"/air/*.air -o "$LIBRARY"
    rm -rf "$OUT/air"
  else
    echo "no Metal compiler on this Mac (it comes with Xcode): the app will compile the speech engine's kernels when it first loads a model" >&2
  fi
fi

echo "$PWD/$OUT"
