#!/usr/bin/env bash
# Build Prism Player + Prism Studio (release) and copy the exes into app/.
# GNU Rust toolchain; WinLibs MinGW supplies gcc/windres. Build output stays outside OneDrive.
set -e
cd "$(dirname "$0")/.."
W=$(cygpath -u "$(ls -d "$LOCALAPPDATA/Microsoft/WinGet/Packages/"*WinLibs*/mingw64/bin | head -1)")
U=$(cygpath -u "$USERPROFILE")
export PATH="$W:$U/.cargo/bin:$PATH"
# fall back to the toolchain itself when the rustup proxies in .cargo/bin are missing
command -v cargo >/dev/null || export PATH="$U/.rustup/toolchains/stable-x86_64-pc-windows-gnu/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$USERPROFILE/PrismMediaBuild/target}"
cargo build --release
cp "$CARGO_TARGET_DIR/release/prism-player.exe" "$CARGO_TARGET_DIR/release/prism-studio.exe" app/
echo "built → app/prism-player.exe, app/prism-studio.exe"
