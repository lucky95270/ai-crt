# SecureCRT / SecureFX 9.6.3 — static inventory and Rust parity plan

This document records the read-only analysis of the reference package
`原始便捷包/SecureCRT SecureFX_9.6.3_x64_绿色汉化版-20250613.zip` and the
milestones for a clean-room Rust rewrite with web/mobile parity.

## Legal and engineering boundaries

- Only static inspection and black-box behaviour observation are used: archive
  listing, bundled documentation (`*.TXT`, `*.chm`), CLI `--help`, resource and
  string inspection, lab protocol tests against our own SSH/Telnet/FTP servers.
- The package's license-related components (`Activator.exe`, `vkeygen.exe`,
  `vpka.exe`, `LicenseHelper.exe`, registry/cleanup scripts and the
  `EnterLicenseData` videos) are **never executed, copied, or emulated**. No
  license/DRM bypass is implemented.
- No third-party DLLs, EXEs, fonts, icons, menus, scripts or trademarks are
  shipped in `ai-crt`. Behaviour is re-implemented from public protocol
  standards and observed user-visible behaviour; outputs use the `ai-crt` name
  and our own assets.

## Package inventory (177 entries)

| Group | Observed entries | Notes |
| --- | --- | --- |
| Applications | `SecureCRT.exe`, `SecureFX.exe` | Terminal client + file transfer client |
| Help/docs | `SecureCRT.chm`, `SecureFX.chm`, `SecureCRT_README.TXT`, `SecureCRT_HISTORY.TXT`, `SecureFX_Readme.txt`, `SecureFX_History.txt`, `SecureCRT_SecureFX_EULA.TXT` | Feature documentation |
| CLI tools | `vsftp.exe`, `vsh.exe`, `sfxcl.exe`, `vcp.exe`, `vsftp/vsh` | Command-line SFTP, remote exec, SecureFX batch (`sfxcl`), copy (`vcp`) |
| Scripting | `vpython27.zip`, `Scripts/*.py`, `Scripts/*.vbs` (28 files), `Scripts/VRALib/Readme.txt` | Python/VBScript automation API (sessions, send/expect, logging, multi-session commands) |
| Keymaps | `CRiSP.key`, `doorway.key`, `tn3270.key`, `VShell.key`, `vt100.key`, `vt220.key`, `vt220-linux.key`, `vt400.key`, `wyse50.key` | Terminal emulation/input mappings |
| Menus / button bar | `Menus/*.mnu` (`default`, `allsystem`, `example`, `Japanese`, `kiosk`) + icons | Accelerator table + command string table (e.g. Connect, Connect in Tab/Tile, Local Shell, Scratchpad, New SFTP Tab, Command Window, Session Manager, Active Sessions, zoom) |
| Fonts | `VT100.FON`, `VT100DB.FON`, `VT100DT.FON`, `VT100W.FON` | Terminal bitmap fonts |
| Protocols/flags | `SSH1.enable` | Optional legacy SSH1 toggle |
| Excluded (never used) | `Activator.exe`, `vkeygen.exe`, `vpka.exe`, `LicenseHelper.exe`, `*绿化安装.bat`, `*卸载清理.bat`, registry files, license videos | License / installation helpers |

## Feature domains to replicate and status in ai-crt

| Domain | Target capability | Current ai-crt status |
| --- | --- | --- |
| Terminal emulation | VT100/102/220/320/400, ANSI, Linux console, SCO ANSI, Wyse 50/60, TN3270; keymaps; truecolor; Unicode/CJK; scrollback; resize | Core VT/ANSI state machine, 16/256/truecolor, Unicode width, alternate screen, scrollback (`crates/ai-crt-terminal`); emulation presets/keymaps/Wyse/TN3270 pending |
| Transports | SSH2 (password, public key, keyboard-interactive, certs), Telnet, Serial, Local PTY, RDP, SSH1 gated | SSH2 (password/public key/keyboard-interactive) + Telnet + RDP (`ironrdp-agent`) + local PTY shell (`ai-crt shell`) done; Serial and certificate auth pending; SSH1 excluded by default |
| File transfer (SecureFX) | SFTP, SCP, FTP/FTPS, HTTP(S), WebDAV, S3; queue, resume, sync, site-to-site, Zmodem | SFTP, SCP, plain FTP (`ai-crt ftp`) and one-way SFTP directory sync (`ai-crt sync`) done; FTPS, HTTP(S), WebDAV, S3, transfer queue/resume, bidirectional sync and Zmodem pending |
| CLI tools parity | `vsftp`/`vsh`/`sfxcl`/`vcp` equivalents | `ai-crt sftp`, `ai-crt scp` done; batch/exec/compare tools pending |
| Sessions | Session manager (tree, folders), saved sessions, import/export, quick connect, tabs/tiles, multi-session send, command window, scratchpad | Saved profiles + known hosts + quick connect + single/multi-tab terminal UI; session tree, command window, scratchpad, tile layout pending |
| Automation | Script runtime (was VBScript/Python) | Planned: sandboxed Rust/Lua/WASM scripting API; not started |
| Tunnels/proxies | Local/remote/dynamic forwarding, ProxyJump/bastion, HTTP/SOCKS proxy, agent forwarding | Local TCP forwarding, remote forwarding, dynamic SOCKS5 proxy and ProxyJump chains implemented (`ai-crt forward --local/--dynamic/--remote`, `--jump`, verified end-to-end against WSL nodes); HTTP/SOCKS proxy and agent forwarding pending |
| Logging/printing/themes | Raw/annotated logs, replay, printable output, color schemes | Raw SSH session logging to per-session files (`--log-dir` / `AI_CRT_LOG_DIR`) done; annotated logs, replay, telnet logging, printing and themes pending |
| Desktop app | Native window app, settings | `AI CRT.exe` (Windows, WebView2) / `ai-crt-gui` (macOS, WKWebView) native window app added; Linux uses browser desktop mode |
| Web client | Browser terminal + SFTP + session management + RDP via web, low latency, token auth, PWA | Done (WebSocket binary protocol, xterm.js UI, PWA, auth token, update banner) |
| Mobile apps | Complete standalone apps with enable/disable + port settings | Android: embedded gateway (4 ABIs) + bundled web UI (14.5 MB APK). iOS: in-process gateway static library + bundled web UI + settings |
| Deployment | binaries, deb/rpm, Docker images/archives, Compose, Kubernetes, Helm, systemd, SBOM, SHA256SUMS, latest.json | Done for v0.2.0 |

## Milestones

1. **M1 — Desktop app and mobile completeness (delivered in v0.2.0 round):**
   native desktop window (`ai-crt-gui`), Android embedded gateway for four
   ABIs, iOS in-process gateway (`ai-crt-mobile`), shared enable/disable + port
   settings on every client.
2. **M2 — Session manager parity:** session tree/folders, tabs/tiles, command
   window (send to active/all/group), scratchpad, quick-connect presets,
   import/export of SecureCRT-style XML/INI inventories (own parser), button
   bar from `.mnu`-compatible action definitions.
3. **M3 — Terminal emulation parity:** emulation presets (VT100/220/320/400,
   ANSI, Linux, SCO ANSI, Wyse 50/60, TN3270), keymap editor/import, terminal
   fonts, mouse reporting, OSC 8 links, search/highlight, printing.
4. **M4 — Transport and tunnel parity:** serial (Windows/Linux/macOS), local
   PTY, keyboard-interactive and certificate auth, SSH local/remote/dynamic
   forwarding, ProxyJump chains, HTTP/SOCKS proxy, reconnect/heartbeat.
5. **M5 — SecureFX parity:** FTP/FTPS, HTTP(S), WebDAV, S3, transfer queue with
   pause/resume/retry, directory sync, Zmodem; `ai-crt vsh/sfxcl/vcp` batch CLI.
6. **M6 — Automation and logging:** script runtime + recorded-session replay,
   structured logging/redaction, custom color themes, full web parity for all
   M2–M5 capabilities.

Each milestone ships with unit/integration tests, lab interop evidence and a
verification note under `docs/verification/`.
