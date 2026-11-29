#!/usr/bin/env bash
# Build only Prism Studio (release) and copy it into app/ — leaves prism-player.exe alone
# (use this while another session works on the Player).
set -e
cd "$(dirname "$0")/.."
W=$(cygpath -u "$(ls -d "$LOCALAPPDATA/Microsoft/WinGet/Packages/"*WinLibs*/mingw64/bin | head -1)")
U=$(cygpath -u "$USERPROFILE")
export PATH="$W:$U/.cargo/bin:$PATH"
command -v cargo >/dev/null || export PATH="$U/.rustup/toolchains/stable-x86_64-pc-windows-gnu/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$USERPROFILE/PrismMediaBuild/target}"
cargo build --release -p prism-studio
cp "$CARGO_TARGET_DIR/release/prism-studio.exe" app/
echo "built → app/prism-studio.exe"
