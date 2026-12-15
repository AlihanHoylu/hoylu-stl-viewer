#!/usr/bin/env bash
# Builds the Windows binaries and the installer inside Docker. Output: dist/
set -euo pipefail
cd "$(dirname "$0")/.."

IMAGE=hoylu-winbuild
TARGET=x86_64-pc-windows-msvc
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

if ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    docker build -f docker/Dockerfile.winbuild -t "$IMAGE" docker
fi

docker run --rm \
    -v "$PWD":/src \
    -v hoylu-cargo-registry:/usr/local/cargo/registry \
    -v hoylu-target:/target \
    "$IMAGE" bash -euc "
        cargo xwin build --release --locked --target $TARGET --workspace
        mkdir -p dist
        cp /target/$TARGET/release/{hoylu.exe,hoylu-cli.exe,hoylu_thumbnailer.dll} dist/
        makensis -V2 -DVERSION=$VERSION installer/hoylu.nsi
        # Fixed name so .../releases/latest/download/hoylu-setup.exe is always the newest installer.
        cp dist/hoylu-setup-$VERSION.exe dist/hoylu-setup.exe
    "
ls -lh dist
