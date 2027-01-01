#!/bin/sh
# Launch AI CRT from an unpacked bundle: prefer the native desktop window
# (ai-crt-gui), otherwise start the loopback gateway and open the browser.
dir="$(cd "$(dirname "$0")" && pwd)"
for candidate in "$dir/ai-crt-gui" "$dir/../ai-crt-gui"; do
  if [ -x "$candidate" ]; then
    exec "$candidate" "$@"
  fi
done
if [ -x "$dir/ai-crt" ]; then
  exec "$dir/ai-crt" desktop "$@"
fi
exec "$dir/../ai-crt" desktop "$@"
