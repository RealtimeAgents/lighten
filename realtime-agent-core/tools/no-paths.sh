# For the scripts that make packages, which stand in the folder of one system's app and read this with `.`:
# what they build then names no folder of the computer it is built on. The compilers write the path of a
# source file into the program wherever it can stop with a message, and the user's name is in it.
#   $NO_PATHS   for rustc; the C and C++ parts take theirs from the environment.
ROOT="$(cd .. && pwd)"
CARGO_AT="${CARGO_HOME:-$HOME/.cargo}"
# Of several that fit the last one counts.
NO_PATHS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$CARGO_AT=~/.cargo --remap-path-prefix=$ROOT=lighten"
for flags in CFLAGS CXXFLAGS OBJCFLAGS OBJCXXFLAGS; do
  eval "export $flags=\"\${$flags:-} -ffile-prefix-map=$HOME=~ -ffile-prefix-map=$CARGO_AT=~/.cargo -ffile-prefix-map=$ROOT=lighten\""
done
# Microsoft's name for what its compiler is told beside its command, which clang-cl reads as well.
export CL="/clang:-ffile-prefix-map=$HOME=~ /clang:-ffile-prefix-map=$CARGO_AT=~/.cargo /clang:-ffile-prefix-map=$ROOT=lighten"
