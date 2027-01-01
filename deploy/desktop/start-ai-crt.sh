#!/bin/sh
# Launch AI CRT in desktop mode from an unpacked bundle.
# Works when placed next to ai-crt (macOS/Windows-style layout) or inside
# desktop/ next to the binary at the bundle root (Linux tarball layout).
dir="$(cd "$(dirname "$0")" && pwd)"
if [ -x "$dir/ai-crt" ]; then
  exec "$dir/ai-crt" desktop "$@"
fi
exec "$dir/../ai-crt" desktop "$@"
