#!/bin/sh
# The public site into a directory: the page, the emulator and our own
# firmware.  Never the stock firmware, a bootloader or a flash dump.
#     publish.sh OUTPUT_DIR ra89r_fw.bin
set -e
web=$(cd "$(dirname "$0")" && pwd)
repo=$web/../../..
"$web/build.sh"
mkdir -p "$1"
cp "$web"/index.html "$web"/style.css "$web"/main.js "$web"/worker.js "$web"/face.js "$web"/ra89remu.wasm "$1"
cp "$2" "$1/demo.bin"
cp "$repo/LICENSE" "$repo/NOTICE" "$1"
touch "$1/.nojekyll"
