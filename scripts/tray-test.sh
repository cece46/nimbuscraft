#!/usr/bin/env bash
# Tests the Linux tray icon in Docker, from macOS or Linux:
#
#   scripts/tray-test.sh [wayland|x11]
#
# It builds NimbusCraft for Linux in a container (the target folder is the
# Docker volume nimbuscraft-target, so the build of this computer does not
# change), then runs scripts/tray-test/run.sh. The screenshots and logs go
# to target/tray-test.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
docker build -q -t nimbuscraft-tray-test "$root/scripts/tray-test" >/dev/null
mkdir -p "$root/target/tray-test"
docker run --rm \
    -v "$root":/src:ro \
    -v "$root/target/tray-test":/out \
    -v nimbuscraft-target:/target \
    -v nimbuscraft-cargo:/root/.cargo/registry \
    -e CARGO_TARGET_DIR=/target -w /src \
    nimbuscraft-tray-test \
    bash -c 'cargo build -p nimbuscraft && scripts/tray-test/run.sh /target/debug/nimbuscraft /out "$@"' -- "$@"
