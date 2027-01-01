#!/bin/bash
# Double-click launcher for macOS: starts the local browser UI.
cd "$(dirname "$0")" || exit 1
exec ./ai-crt desktop "$@"
