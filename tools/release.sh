#!/usr/bin/env bash
# Build the files people download (Portable zip + Setup.exe) from GitHub Releases (Git Bash, from prism-media/):
#   bash tools/release.sh → %USERPROFILE%\PrismMediaBuild\dist\Prism-Media-<ver>-win-Portable.zip
# The zip holds one folder "Prism Media" (prism.app.json, both exes, runtime\) — the in-app updater and Prism Hub
# look for a .zip whose name has "win" / "portable". Also refreshes app\ (the desktop shortcuts) via build.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
VER=$(sed -n 's/^version = "\([^"]*\)".*/\1/p' Cargo.toml | head -1)
grep -q "\"version\": \"$VER\"" app/prism.app.json || { echo "app/prism.app.json version != Cargo.toml $VER"; exit 1; }
bash tools/build.sh
DIST="$USERPROFILE/PrismMediaBuild/dist"
STAGE="$DIST/stage/Prism Media"
rm -rf "$DIST/stage"; mkdir -p "$STAGE"
cp app/prism-player.exe app/prism-studio.exe app/prism.app.json app/prism.config.json LICENSE "$STAGE/"
cp -r app/runtime "$STAGE/"
ZIP="$DIST/Prism-Media-$VER-win-Portable.zip"
rm -f "$ZIP"
/c/Windows/System32/tar.exe -a -c -f "$(cygpath -w "$ZIP")" -C "$(cygpath -w "$DIST/stage")" "Prism Media"
# Setup.exe (installer) from the same staged folder
SETUP="$DIST/Prism-Media-$VER-Setup.exe"
rm -f "$SETUP"
NSIS="${NSIS:-$USERPROFILE/PrismCamBuild/nsis-dl/nsis-3.08}"
"$NSIS/makensis.exe" -V2 "-DVERSION=$VER" "-DSRC=$(cygpath -w "$STAGE")" "-DOUT=$(cygpath -w "$SETUP")" \
  "-DICON=$(cygpath -w "$PWD/player/assets/icon.ico")" "$(cygpath -w "$PWD/tools/installer.nsi")"
ls -l "$ZIP" "$SETUP"
