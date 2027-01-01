#!/bin/bash
# Double-click launcher for macOS: opens the native AI CRT window when the
# GUI binary is bundled, otherwise starts the local browser UI.
cd "$(dirname "$0")" || exit 1
if [ -x ./ai-crt-gui ]; then
  exec ./ai-crt-gui "$@"
fi
exec ./ai-crt desktop "$@"
