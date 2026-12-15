#!/usr/bin/env bash
# Copies the Windows build to a test PC over SSH, registers the thumbnail
# handler for the SSH user and runs smoke tests on the given STL files.
#
#   WIN_HOST=kullanici@ofis-pc scripts/deploy-win.sh ornek.stl [diger.stl ...]
#
# The PC needs Windows' built-in OpenSSH Server. Thumbnails rendered through
# the registered handler are copied back to dist/remote-thumbs/.
set -euo pipefail
cd "$(dirname "$0")/.."

: "${WIN_HOST:?WIN_HOST=kullanici@bilgisayar olarak ayarlayın}"
REMOTE_DIR="${WIN_DIR:-hoylu-dev}"

[ -f dist/hoylu.exe ] || scripts/build-win.sh

ssh "$WIN_HOST" "if not exist $REMOTE_DIR mkdir $REMOTE_DIR"
scp -q dist/hoylu.exe dist/hoylu-cli.exe scripts/win/dev-register.ps1 "$WIN_HOST:$REMOTE_DIR/"
# The shell keeps a loaded handler DLL locked, so every deploy uses a new file name.
DLL="hoylu_thumbnailer-$(date +%Y%m%d%H%M%S).dll"
scp -q dist/hoylu_thumbnailer.dll "$WIN_HOST:$REMOTE_DIR/$DLL"
ssh "$WIN_HOST" "powershell -NoProfile -ExecutionPolicy Bypass -File $REMOTE_DIR\\dev-register.ps1 -Dll $DLL"

if [ $# -gt 0 ]; then
    mkdir -p dist/remote-thumbs
    for stl in "$@"; do
        name=$(basename "$stl")
        scp -q "$stl" "$WIN_HOST:$REMOTE_DIR/$name"
        ssh "$WIN_HOST" "cd $REMOTE_DIR && hoylu-cli.exe analyze \"$name\" && hoylu-cli.exe shell-thumb \"$name\" \"$name.png\""
        scp -q "$WIN_HOST:$REMOTE_DIR/$name.png" "dist/remote-thumbs/$name.png"
    done
    echo "Simgeler: dist/remote-thumbs/"
fi
