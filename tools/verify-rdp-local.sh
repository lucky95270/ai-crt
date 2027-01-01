#!/usr/bin/env bash
# End-to-end RDP verification against a Windows RDP host (local or remote).
#
# Requirements:
#   - ai-crt v0.2.0 with its bundled ironrdp-agent (or set AI_CRT_RDP_AGENT)
#   - An RDP server reachable at RDP_HOST:RDP_PORT and a test account
#   - A desktop session that shows the Command Prompt through the taskbar
#     search box at the configured click coordinates (defaults assume 1280x720)
#
# Environment:
#   AI_CRT_BIN        path to ai-crt (default: ai-crt on PATH); every call goes
#                     through `ai-crt rdp ...`
#   RDP_HOST          default 127.0.0.1
#   RDP_PORT          default 3389
#   RDP_USER          test account name (required)
#   RDP_PASSWORD      test account password (required)
#   RDP_DOWNLOAD_DIR  local directory for the RDPDR download device DL
#   RDP_RESULTS       results file (default ./rdp-verify-results.txt)
#   RDP_LOCAL_FILE    optional local file offered to the remote clipboard
#   RDP_CONFIRM_CLICK "x,y"  click to accept "another user is signed in" (default 575,505)
#   RDP_SEARCH_CLICK  "x,y"  taskbar search box click (default 530,695)
#   RDP_CMD_WAIT      seconds to wait for the Command Prompt window (default 4)
#   RDP_SKIP_LOGON    set to 1 when the desktop is already logged in and idle
#
# The RDPDR download-only sink only accepts browser-style downloads: create a
# new file with write-only access plus DELETE, write it, then publish it with a
# rename whose FileRenameInfo carries the full destination path
# (\\tsclient\DL\<name>). The helper below is delivered to the remote through
# the clipboard and executed with `iex (Get-Clipboard -Raw)`.
set -u

RDP_HOST="${RDP_HOST:-127.0.0.1}"
RDP_PORT="${RDP_PORT:-3389}"
: "${RDP_USER:?set RDP_USER}"
: "${RDP_PASSWORD:?set RDP_PASSWORD}"
RDP_DOWNLOAD_DIR="${RDP_DOWNLOAD_DIR:-$(pwd)/rdp-downloads}"
RDP_RESULTS="${RDP_RESULTS:-$(pwd)/rdp-verify-results.txt}"
RDP_CONFIRM_CLICK="${RDP_CONFIRM_CLICK:-575,505}"
RDP_SEARCH_CLICK="${RDP_SEARCH_CLICK:-530,695}"
RDP_CMD_WAIT="${RDP_CMD_WAIT:-4}"
RDP_SKIP_LOGON="${RDP_SKIP_LOGON:-0}"
RDP_LOCAL_FILE="${RDP_LOCAL_FILE:-}"
AI_CRT_BIN="${AI_CRT_BIN:-ai-crt}"

mkdir -p "$RDP_DOWNLOAD_DIR"
: > "$RDP_RESULTS"

now() { date +%s%3N; }
res() { echo "$*" | tee -a "$RDP_RESULTS"; }
rdp() { "$AI_CRT_BIN" rdp "$@"; }
frame() { rdp status 2>&1 | awk '/^frame:/ {print $2}'; }
key() {
  rdp key-scancode --scancode "$1" --pressed true >/dev/null 2>&1
  rdp key-scancode --scancode "$1" --pressed false >/dev/null 2>&1
}
click() {
  rdp mouse-move --x "$1" --y "$2" >/dev/null 2>&1
  rdp mouse-button --button left --pressed true >/dev/null 2>&1
  rdp mouse-button --button left --pressed false >/dev/null 2>&1
}
click_pair() { click "${1%%,*}" "${1##*,}"; }
type_slow() {
  local text="$1" chunk="${2:-16}" delay="${3:-0.22}" pos=0 len=${#1}
  while [ "$pos" -lt "$len" ]; do
    rdp type-unicode --text "${text:$pos:$chunk}" >/dev/null 2>&1 || return 1
    pos=$((pos + chunk))
    sleep "$delay"
  done
}
run_remote() { type_slow "$1" || return 1; sleep 0.35; key 0x1C; }

agent_doctor="$(rdp doctor --json 2>&1)" || { echo "$agent_doctor"; exit 1; }
res "engine=$agent_doctor"

rdp daemon stop >/dev/null 2>&1
sleep 0.5
rdp daemon start --rdpdr-download-dir "$(cd "$RDP_DOWNLOAD_DIR" && pwd -W 2>/dev/null || pwd)" >/dev/null 2>&1
sleep 1

start=$(now)
rdp connect --no-prompt --server "$RDP_HOST:$RDP_PORT" -u "$RDP_USER" -p "$RDP_PASSWORD" >/dev/null 2>&1
connected=0
for _ in $(seq 1 100); do
  state="$(rdp status 2>&1)"
  if echo "$state" | grep -q 'state: Connected'; then connected=1; break; fi
  if echo "$state" | grep -q -E 'state: (Failed|Disconnected)'; then res "$state"; break; fi
  sleep 0.2
done
res "connected=$connected connect_ms=$(( $(now) - start ))"
[ "$connected" = 1 ] || exit 1
sleep 1.2

if [ "$RDP_SKIP_LOGON" != 1 ]; then
  click_pair "$RDP_CONFIRM_CLICK"
  start=$(now)
  ready=0
  for _ in $(seq 1 90); do
    sleep 1.5
    sid="$(qwinsta 2>/dev/null | awk -v u="$RDP_USER" 'index($0, u) {print $3; exit}')"
    if [ -n "$sid" ]; then
      exp="$(powershell -NoProfile -Command "(Get-Process explorer -ErrorAction SilentlyContinue | Where-Object { \$_.SessionId -eq $sid } | Measure-Object).Count" 2>/dev/null | tr -d '\r ')"
      if [ -n "$exp" ] && [ "$exp" != 0 ]; then ready=1; break; fi
    fi
  done
  res "desktop_ready=$ready logon_to_desktop_ms=$(( $(now) - start ))"
  [ "$ready" = 1 ] || exit 1
  sleep 1
fi

# Open Command Prompt through the taskbar search box.
click_pair "$RDP_SEARCH_CLICK"; sleep 1.5
rdp type-unicode --text "cmd" >/dev/null 2>&1; sleep 1.0; key 0x1C; sleep "$RDP_CMD_WAIT"

# Clipboard text: local -> remote -> local round trip and remote -> local.
rdp clipboard-set --text 'ai-crt-rdp-verify-2027' >/dev/null 2>&1; sleep 0.8
run_remote 'powershell -NoProfile -c "Set-Clipboard ((Get-Clipboard)+'"'"'-acked'"'"')"'; sleep 2.5
res "clipboard_text_local_to_remote_roundtrip=$(rdp clipboard-get 2>&1 | head -1 | tr -d '\r')"
run_remote 'powershell -NoProfile -c "Set-Clipboard '"'"'remote-origin-2027'"'"'"'; sleep 2.5
res "clipboard_text_remote_to_local=$(rdp clipboard-get 2>&1 | head -1 | tr -d '\r')"

# Input -> frame latency samples (echoed into the Command Prompt).
for i in 1 2 3 4 5; do
  n="$(frame)"; t1="$(now)"
  rdp type-unicode --text "x" >/dev/null 2>&1
  out="$(rdp wait-frame --after-frame "$n" --timeout-ms 4000 2>&1)"
  t2="$(now)"; nf="$(echo "$out" | awk '/^frame:/ {print $2}')"
  res "input_latency_sample_$i=$((t2 - t1))ms frame_before=$n frame_after=$nf"
done
rdp key-scancode --scancode 0x1D --pressed true >/dev/null 2>&1; key 0x2E
rdp key-scancode --scancode 0x1D --pressed false >/dev/null 2>&1; sleep 0.8

# Remote -> local file through the RDPDR download directory.
dl_script=$(cat <<'PS'
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class RdpDl {
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
  static extern SafeFileHandle CreateFileW(string n, uint a, uint s, IntPtr sa, uint cd, uint f, IntPtr t);
  [DllImport("kernel32.dll", SetLastError=true)]
  static extern bool WriteFile(SafeFileHandle h, byte[] b, uint n, out uint w, IntPtr o);
  [DllImport("kernel32.dll", SetLastError=true)]
  static extern bool SetFileInformationByHandle(SafeFileHandle h, int c, byte[] i, uint s);
  public static string Put(string tmp, string fin, byte[] data) {
    var h = CreateFileW(tmp, 0x40010000u, 0, IntPtr.Zero, 1, 0x80, IntPtr.Zero);
    if (h.IsInvalid) return "create:" + Marshal.GetLastWin32Error();
    uint w; if (!WriteFile(h, data, (uint)data.Length, out w, IntPtr.Zero)) return "write:" + Marshal.GetLastWin32Error();
    byte[] nb = System.Text.Encoding.Unicode.GetBytes(fin);
    byte[] info = new byte[20 + nb.Length + 2];
    BitConverter.GetBytes((uint)nb.Length).CopyTo(info, 16);
    nb.CopyTo(info, 20);
    bool ok = SetFileInformationByHandle(h, 3, info, (uint)info.Length);
    int err = ok ? 0 : Marshal.GetLastWin32Error();
    h.Dispose();
    return ok ? ("ok:" + w) : ("rename:" + err);
  }
}
"@
[RdpDl]::Put('\\tsclient\DL\rdp-transfer.tmp','\\tsclient\DL\rdp-transfer.txt',[Text.Encoding]::UTF8.GetBytes('ai-crt-rdp-file-2027'))
PS
)
rdp clipboard-set --text "$dl_script" >/dev/null 2>&1; sleep 1
rm -f "$RDP_DOWNLOAD_DIR/rdp-transfer.txt" "$RDP_DOWNLOAD_DIR/rdp-transfer.tmp" 2>/dev/null
t1="$(now)"; run_remote 'powershell -NoProfile -c "iex (Get-Clipboard -Raw)"'
ok=0; elapsed=0
for _ in $(seq 1 100); do
  if [ -f "$RDP_DOWNLOAD_DIR/rdp-transfer.txt" ]; then ok=1; elapsed=$(( $(now) - t1 )); break; fi
  sleep 0.25
done
res "file_transfer_remote_to_local_ok=$ok elapsed_ms=$elapsed content=$(tr -d '\r\n' < "$RDP_DOWNLOAD_DIR/rdp-transfer.txt" 2>/dev/null)"

# Local -> remote file through the clipboard file list + Explorer paste.
if [ -n "$RDP_LOCAL_FILE" ] && [ -f "$RDP_LOCAL_FILE" ]; then
  local_hash="$(sha256sum "$RDP_LOCAL_FILE" | awk '{print toupper($1)}')"
  rdp clipboard-set-files "$(cd "$(dirname "$RDP_LOCAL_FILE")" && pwd -W 2>/dev/null || pwd)/$(basename "$RDP_LOCAL_FILE")" >/dev/null 2>&1
  sleep 1.5
  run_remote 'explorer C:\Users\%USERNAME%\Downloads'; sleep 4
  rdp key-scancode --scancode 0x1D --pressed true >/dev/null 2>&1
  rdp key-scancode --scancode 0x2F --pressed true >/dev/null 2>&1
  rdp key-scancode --scancode 0x2F --pressed false >/dev/null 2>&1
  rdp key-scancode --scancode 0x1D --pressed false >/dev/null 2>&1
  sleep 4
  # Refocus the Command Prompt (left edge) and ask the remote for the hash.
  click 120 600; sleep 0.8
  name="$(basename "$RDP_LOCAL_FILE")"
  run_remote "powershell -NoProfile -c \"(Get-FileHash C:\\Users\\\$env:USERNAME\\Downloads\\$name).Hash | Set-Clipboard\""
  remote_hash=""
  for _ in $(seq 1 40); do
    sleep 0.5
    remote_hash="$(rdp clipboard-get 2>&1 | head -1 | tr -d '\r ')"
    [ ${#remote_hash} -eq 64 ] && break
  done
  res "file_transfer_local_to_remote_local_sha256=$local_hash remote_sha256=$remote_hash sha256_match=$([ "$local_hash" = "$remote_hash" ] && echo 1 || echo 0)"
fi

rdp disconnect >/dev/null 2>&1
echo "results written to $RDP_RESULTS"
