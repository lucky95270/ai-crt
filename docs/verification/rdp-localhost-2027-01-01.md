# RDP end-to-end verification on localhost (2027-01-01)

Verification of the RDP client path shipped in `ai-crt v0.2.0`: the
`ai-crt rdp` subcommand forwards to the bundled Apache-2.0
`ironrdp-agent 0.2.0` engine (see `apps/ai-crt/src/rdp.rs`). The test used a
temporary local Windows account and the Windows RDP server on the same machine
(`127.0.0.1:3389`), as requested.

## Environment

| Item | Value |
| --- | --- |
| Host | Windows 11 Pro, build 10.0.26300.10251 |
| RDP server | `TermService` running, `fDenyTSConnections=0`, NLA enabled, TCP 3389 |
| Temporary account | `aicrt_rdp` (member of `Remote Desktop Users`, deleted after the test) |
| RDP engine | `ironrdp-agent 0.2.0`, SHA-256 fingerprint of the self-signed RDP certificate pinned with `cert trust 127.0.0.1:3389 28db3d18…4169` |
| Display | 1280x720, 32-bit colour |

Reproduction script: `tools/verify-rdp-local.sh` (run from Git Bash with
`AI_CRT_RDP_AGENT` pointing at the engine, or with `AI_CRT_BIN` pointing at
`ai-crt` so every step goes through `ai-crt rdp …`).

## Results

### Connection and session start-up

| Measurement | Result |
| --- | --- |
| TCP + TLS + CredSSP connect until `status` reports `Connected` | 864 ms (cold start); 551 ms on reconnect to an existing session |
| First rendered frame (1280x720 logon screen, PNG 440 KB) | within ~1.2 s of `Connected` |
| Logon screen → usable desktop (`explorer.exe` in the session) | 22.9 s for an existing profile, 42 s for the very first logon of a new profile (Windows profile creation) |
| Desktop frame (PNG 1.59 MB) | rendered correctly, Start menu, taskbar and all desktop icons visible |

### Input → frame response

Measured by reading the current `frame` counter, sending one key through
`type-unicode`, and timing `wait-frame --after-frame N` until a newer frame
arrived (typed into an open Command Prompt window so the only visual change is
the keystroke echo):

| Sample | Latency |
| --- | --- |
| 1 | 135 ms |
| 2 | 136 ms |
| 3 | 133 ms |
| 4 | 137 ms |
| 5 | 170 ms |
| **Average** | **142 ms** (min 133 ms, max 170 ms) |

The figure includes process start-up of the CLI calls (~130 ms measured for an
idle `wait-frame`), so the on-wire round trip is below that. Typing into the
Start-menu search box (which animates the results panel) measured 222–293 ms.

### Clipboard text

| Direction | Test | Result |
| --- | --- | --- |
| Local → remote → local | `clipboard-set --text ai-crt-rdp-verify-2027`; remote PowerShell ran `Set-Clipboard ((Get-Clipboard)+'-acked')`; local `clipboard-get` | `ai-crt-rdp-verify-2027-acked` — pass |
| Remote → local | remote `Set-Clipboard 'remote-origin-2027'`; local `clipboard-get` | `remote-origin-2027` — pass |

### File transfer

| Direction | Mechanism | Result |
| --- | --- | --- |
| Remote → local | RDPDR download-only directory `DL` (`daemon start --rdpdr-download-dir <dir>`), browser-style **create new + write + rename publish** via `CreateFileW(CREATE_NEW, GENERIC_WRITE\|DELETE)` + `SetFileInformationByHandle(FileRenameInfo)` | `rdp-transfer.txt` (20 bytes, `ai-crt-rdp-file-2027`) arrived in the local download directory in 3.0 s (including PowerShell/Add-Type start-up) — pass |
| Local → remote | Clipboard file offer `clipboard-set-files local-to-remote.bin` (40,960 bytes), then Ctrl+V in remote Explorer (`下载` folder) | `local-to-remote.bin` (40.0 KB) appeared; remote `Get-FileHash` returned `DFB4847DE067BACF1057C453E3860AC05782032AC193B011B1C2BFEE36A8636B`, identical to the local SHA-256 — pass (4.1 s including PowerShell start-up) |

Implementation notes discovered during the test:

- The download-only RDPDR sink only admits `FILE_CREATE` (create-new) with
  write-only access plus `DELETE`, and publishes a file only when the remote
  renames it while the handle is open (`FileRenameInfo`, `ReplaceIfExists =
  false`). Plain `cmd echo > \\tsclient\DL\file` or
  `[IO.File]::WriteAllText` are rejected with *access denied* by design.
- The Windows RDPDR client requires the **full destination path** in
  `FileRenameInfo` (`\\tsclient\DL\rdp-transfer.txt`); a bare file name is
  rejected locally with Win32 error 17 (`ERROR_NOT_SAME_DEVICE`).
- `clipboard-set-files` was received by the remote Windows clipboard
  (`FileGroupDescriptorW`, `Preferred DropEffect`) and Explorer paste completed
  the transfer. PowerShell's `Get-Clipboard -Format FileDropList` cannot read
  `FileGroupDescriptorW` directly (returns `$null`), and the engine's
  `clipboard-list-files` did not surface files offered by Windows 11 `rdpclip`
  in this environment; use Explorer paste (or `ai-crt sftp`/`ai-crt scp` for
  scripted transfers) for the local → remote direction.

### Clean-up

The RDP session was disconnected, the temporary account's session was logged
off, the Administrator console session was restored with `tscon`, and the
temporary account and RDP server settings were reverted after verification.
