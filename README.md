# ai-crt

`ai-crt` is an independent, clean-room remote terminal, file-transfer and RDP
platform written in Rust and TypeScript. The project targets native desktop and
mobile shells, bare-metal binaries, browsers, OCI containers, Kubernetes, and
Helm deployments.

The reference package in `原始便捷包/` is local working material only. It is
excluded from Git and from every build artifact. `ai-crt` does not contain or
execute its binaries, license-bypass components, trademarks, icons, fonts, or
proprietary resources.

## International availability

`ai-crt` is built for worldwide use. The release pipeline publishes native
packages for every major client platform and architecture so users in the
world's largest population and technology markets can install and update the
same product:

- **Most populous countries** — India, China, the United States, Indonesia and
  Pakistan: Linux `.deb`/`.rpm`/static tarballs (x86_64, aarch64), Windows
  x86_64/aarch64, macOS universal, Android universal APK/AAB (all ABIs), iOS
  xcarchive, HarmonyOS PWA, and browser access for any device.
- **Leading technology markets** — the United States, China, Japan, Germany,
  South Korea, India, the United Kingdom, Canada, France and Israel: multi-arch
  container images (`linux/amd64`, `linux/arm64`), Helm chart and raw Kubernetes
  manifests for cloud and on-premises clusters, systemd packages for enterprise
  Linux, and a signed update feed (`latest.json`) for unattended upgrades.

International standards applied to every artifact:

- **Naming** — `ai-crt-v<version>-<platform>-<arch>[-<variant>].<extension>`
  with a `v`-prefixed semantic version, explicit platform, architecture and
  extension; all files are ASCII/UTF-8 safe for CI, mirrors and package
  registries. See [`docs/deployment-packages.md`](docs/deployment-packages.md).
- **Identifiers** — RFC 5646 language tags in desktop entries (`en`, `zh_CN`,
  `hi_IN`, `es`, `id_ID`, `pt_BR`), BCP 47 `i18n` in the web client, UTF-8
  throughout, Unicode-width-aware terminal rendering (CJK, Devanagari, Arabic
  and emoji), and timezone-independent UTC timestamps in manifests.
- **Integrity** — SHA-256 checksums (`SHA256SUMS`), SPDX SBOM, optional cosign
  signatures, reproducible version/arch metadata and an auto-update feed.
- **Portability** — Linux binaries built in Debian 11 (glibc 2.31 baseline, run on Debian 11+, Ubuntu 20.04+, bclinux 21.10 and RHEL 9+), universal
  macOS binaries, Android client with embedded gateway and bundled web UI, standard OCI images and
  Kubernetes/Helm packaging.

## Current milestone

The repository contains a runnable platform foundation:

- Rust VT/ANSI terminal state machine with cursor controls, SGR color,
  alternate screen, scrollback, Unicode width, and resize handling.
- Versioned 16-byte binary WebSocket protocol with bounded payloads.
- SSH2 password and OpenSSH/PKCS#8 public-key authentication, host-key
  fingerprint enforcement, persistent known-host verification after first use,
  PTY/shell channel, resize, keepalive, and streamed input/output using
  `russh`.
- SFTP directory browsing, metadata, temporary-file upload with rename, and
  bounded 64 MiB direct browser download/upload over the same SSH connection.
- SCP file transfer (`ai-crt scp get/put`) and non-interactive SFTP CLI
  (`ls`, `stat`, `mkdir`, `rm`, `mv`, `get`, `put`).
- Basic RFC 854 Telnet with echo/SGA/NAWS/terminal-type negotiation, bounded
  subnegotiation parsing, and the same browser terminal pipeline.
- SSH tunnels: local (`--local`) and remote (`--remote`) TCP forwarding, dynamic
  SOCKS5 proxy (`--dynamic`) and ProxyJump chains (`--jump`) for `sftp`, `scp`
  and `forward`; password/public-key/keyboard-interactive authentication;
  terminal-type presets in the browser connect form.
- RDP client integration through the bundled Apache-2.0 `ironrdp-agent 0.2.0`
  engine (`ai-crt rdp …`), including `ai-crt rdp doctor`, clipboard text and
  file transfer, and an RDPDR download directory.
- Axum gateway with health/info APIs, authenticated WebSocket sessions, public
  bind protection, origin checks, atomic session-profile persistence with
  import/export, Prometheus `/metrics`, and a local demo shell.
- Responsive Vue 3 + xterm.js browser terminal with strict or trust-on-first-use
  host-key policies, saved session profiles with import/export, pinned host-key
  management, Quick connect URL parsing, an update banner, and no credential
  persistence.
- Desktop mode (`ai-crt desktop`, or double-clicking `ai-crt` with no
  arguments) that serves the embedded web UI on loopback and opens the system
  browser; `ai-crt config set web.enabled|web.port` controls enable/disable and
  the port; launchers for Windows, macOS and Linux.
- Complete Android client: bundles the full web UI (`assets/web/`) and the Rust
  gateway for `arm64-v8a`, `armeabi-v7a`, `x86_64` and `x86`
  (`lib/<abi>/libaicrt.so`), with in-app settings to enable/disable the embedded
  service and choose its port. iOS client bundles the full web UI and offers
  enable/disable + gateway host/port settings with an offline fallback. PWA
  shell for browsers and HarmonyOS.
- Docker, Compose, multi-architecture Buildx, Helm, raw Kustomize, systemd,
  GitHub Actions CI, and release automation.

The detailed gap matrix is in
[`docs/feature-parity.md`](docs/feature-parity.md), the production target
architecture is in [`docs/architecture.md`](docs/architecture.md), and verified
test evidence is in [`docs/verification/`](docs/verification/).

## Build locally

Prerequisites:

- Rust 1.89 or newer
- Node.js 24 and npm
- A working platform linker (Visual Studio C++ Build Tools on Windows)

```bash
cd web
npm ci
npm run build

cd ..
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo build --release -p ai-crt
```

Run the gateway:

```bash
cargo run -p ai-crt -- serve --bind 127.0.0.1:8787 --web-root web/dist
```

Open `http://127.0.0.1:8787`. The local demo shell starts automatically. To use
SSH2, select **New connection** and enter the host, user, password, and either a
SHA-256 host-key fingerprint (strict) or explicitly choose trust-on-first-use.

For browser live reload during frontend work:

```bash
cargo run -p ai-crt -- serve --bind 127.0.0.1:8787 --web-root web/dist
cd web
npm run dev
```

Open `http://127.0.0.1:5173`; Vite proxies `/api` to the Rust gateway.

### Command-line tools

```bash
ai-crt --version            # ai-crt v0.2.1
ai-crt version              # ai-crt v0.2.1 protocol-v1

# Desktop mode: loopback gateway + embedded web UI + default browser.
# Double-clicking ai-crt.exe (Windows Explorer), ai-crt (macOS/Linux) or
# running it without arguments starts this mode with the saved settings.
ai-crt desktop
ai-crt desktop --port 9000
ai-crt desktop --no-open --bind 127.0.0.1:9000

# Enable/disable the embedded web service and choose its port (saved per user).
ai-crt config show
ai-crt config set web.enabled false     # desktop launch will not start the web service
ai-crt config set web.enabled true
ai-crt config set web.port 8787
ai-crt serve --port 8787                # headless server on 127.0.0.1:8787


# Saved profiles and pinned host keys (never store passwords/keys).
ai-crt profiles --store data/profiles.json list
ai-crt profiles --store data/profiles.json export > sessions.json
ai-crt profiles --store data/profiles.json import sessions.json --replace
ai-crt known-hosts --store data/known_hosts.json list
ai-crt known-hosts --store data/known_hosts.json forget example.com --port 2222

# SSH file transfer; the first connection pins the host key with --accept-new
# or --fingerprint SHA256:... and later commands reuse the stored pin.
AI_CRT_SSH_PASSWORD=... ai-crt sftp --host example.com --user ops --accept-new ls /srv
AI_CRT_SSH_PASSWORD=... ai-crt sftp --host example.com --user ops put ./app.tar.gz /srv/app.tar.gz
AI_CRT_SSH_PASSWORD=... ai-crt sftp --host example.com --user ops get /srv/report.csv ./report.csv
AI_CRT_SSH_PASSWORD=... ai-crt scp --host example.com --user ops put ./report.csv /srv/report.csv
AI_CRT_SSH_PASSWORD=... ai-crt scp --host example.com --user ops get /srv/report.csv ./report.csv

# Raw SSH session logging: one log file per session under --log-dir.
ai-crt serve --bind 127.0.0.1:8787 --web-root /usr/share/ai-crt/web --log-dir /var/log/ai-crt

# One-way SFTP directory sync (only missing/changed files; --delete removes extras).
ai-crt sync --host example.com --user ops --accept-new --direction upload \
  --local ./site --remote /srv/www
ai-crt sync --host example.com --user ops --direction download \
  --local ./backup --remote /srv/www

# Local shell in a pseudo terminal (ConPTY on Windows, PTY on Unix).
ai-crt shell                                  # interactive login shell
ai-crt shell --command "uname -a" --cols 120 --rows 36

# Plain FTP (passive EPSV/PASV): ls, stat, get, put, mkdir, rm, mv.
AI_CRT_FTP_PASSWORD=... ai-crt ftp --host ftp.example.com --user ops ls /reports
AI_CRT_FTP_PASSWORD=... ai-crt ftp --host ftp.example.com --user ops put ./report.csv /reports/report.csv
AI_CRT_FTP_PASSWORD=... ai-crt ftp --host ftp.example.com --user ops get /reports/report.csv ./report.csv

# SSH tunnels: local TCP forwarding, dynamic SOCKS5 proxy and remote forwarding.
ai-crt forward --host bastion.example.com --user ops --accept-new \
  --local 127.0.0.1:18080:10.0.0.5:80 --dynamic 127.0.0.1:1080 \
  --remote 127.0.0.1:19060:127.0.0.1:19061

# ProxyJump chains work with sftp, scp and forward (--jump [user@]host[:port],...).
ai-crt scp --host 127.0.0.1 --user ops --identity key.pem --accept-new \
  --jump root@jump.example.com:22 put ./file.bin /tmp/file.bin

# RDP: every argument after `rdp` is forwarded to the bundled engine.
ai-crt rdp doctor
ai-crt rdp connect --server rdp.example.com:3389 -u ops -p "$RDP_PASSWORD" --no-prompt
ai-crt rdp status
ai-crt rdp screenshot screen.png
ai-crt rdp clipboard-set --text "hello"
ai-crt rdp disconnect

# Compare the running version with a release update feed (latest.json).
ai-crt update check --feed https://github.com/lucky95270/ai-crt/releases/latest/download/latest.json
ai-crt update download --feed ./latest.json --output ./updates
```

Use `--identity <private-key-file>` (with `AI_CRT_SSH_KEY_PASSPHRASE` when the
key is encrypted) for public-key authentication, and `--json` before the
subcommand for machine-readable output. Uploads write a temporary sibling file
and rename it into place; downloads write a temporary local file and rename it
after the size matches. When invoking from Git Bash on Windows, set
`MSYS_NO_PATHCONV=1` so POSIX remote paths such as `/srv/file` are passed
through unchanged.

In the browser connect dialog, the **Quick connect** field accepts
`ssh://user@host:port`, `sftp://user@host`, `telnet://host[:port]`,
`user@host[:port]`, and `host[:port]` (bracketed IPv6 literals supported).
URLs containing a password are rejected.

### RDP engine

`ai-crt rdp <subcommand>` forwards to `ironrdp-agent` (`0.2.0`), which ships
next to `ai-crt` in every bundle (set `AI_CRT_RDP_AGENT` to override the path).
`ai-crt rdp doctor [--json]` reports whether the engine is present and runnable.
The engine stores its pinned RDP certificate fingerprints in the per-user
`ironrdp-agent` configuration directory; untrusted certificates are rejected
unless explicitly trusted with `ai-crt rdp cert trust <host:port> <sha256>`.

Verified on 2027-01-01 against a local Windows RDP server with a temporary
account — connect 0.86 s, input-to-frame 133–170 ms (average 142 ms), clipboard
text both directions, remote→local file via the RDPDR download directory and
local→remote file via clipboard file offer + Explorer paste (SHA-256 matched).
Details and limitations: [`docs/verification/rdp-localhost-2027-01-01.md`](docs/verification/rdp-localhost-2027-01-01.md).

### Observability

- `GET /api/v1/health` and `GET /api/v1/readyz` return liveness/readiness JSON.
- `GET /metrics` serves Prometheus text metrics: build info, started and active
  sessions by protocol, terminal input/output byte counters, and SFTP file
  operation counts.
- Enable `metrics.enabled=true` in the Helm chart to add `prometheus.io/*`
  scrape annotations to the pod template.

### Automatic updates

Every release publishes `latest.json` next to the release assets. It lists the
version, release URL and each artifact with platform, architecture, kind,
SHA-256 and size:

- `ai-crt update check --feed <url-or-path>` compares the local binary with the
  feed and prints the matching download asset (`--json` for automation).
- `ai-crt update download --feed <url-or-path> [--output <dir>]` downloads the
  best matching asset for the running platform/architecture, verifies its
  SHA-256 against the feed and moves it into the output directory.
- `ai-crt serve --update-feed <url-or-path>` (or `AI_CRT_UPDATE_FEED`) exposes
  `GET /api/v1/update`; the web client checks it on startup and shows an
  update banner with a link to the release notes. Successful checks are cached
  for ten minutes.
- The feed is fetched with the platform `curl` command and supports
  `https://`, `http://`, `file://` and local paths. Private repositories need
  an authenticated mirror or tokenized URL for the feed.

### GitHub release pipeline

Pushing a `v*` tag (or dispatching the `release` workflow with a tag) builds
and publishes (version `0.2.1` shown; see
[`docs/deployment-packages.md`](docs/deployment-packages.md) for the full
package matrix):

| Target | Artifacts |
| --- | --- |
| Web client | `ai-crt-v0.2.1-web-universal-pwa.tar.gz` (PWA bundle embedded in every binary) |
| Linux x86_64 / aarch64 | `ai-crt-v0.2.1-linux-<arch>.tar.gz`, `.deb`, `.rpm` (systemd unit, desktop entry, icons, `ironrdp-agent` included) |
| Windows x86_64 / aarch64 | `ai-crt-v0.2.1-windows-<arch>.zip` (`ai-crt.exe`, `ironrdp-agent.exe`, web UI, launchers) |
| macOS | `ai-crt-v0.2.1-macos-universal.tar.gz` (x86_64 + arm64 via `lipo`, universal engine) |
| Android | `ai-crt-v0.2.1-android-universal.apk` / `.aab` (release-signed when keystore secrets are configured, otherwise `-debug.apk`) |
| iOS | `ai-crt-v0.2.1-ios-universal-unsigned.xcarchive.zip` |
| HarmonyOS | `ai-crt-v0.2.1-harmonyos-universal-pwa.tar.gz` (native HAP needs DevEco SDK) |
| Containers | `ghcr.io/lucky95270/ai-crt:v0.2.1` and `:latest` (amd64 + arm64 manifest list), plus `ai-crt-v0.2.1-linux-amd64-docker.tar.gz` and `ai-crt-v0.2.1-linux-arm64-docker.tar.gz` for `docker load` |
| Helm / Kubernetes | `ai-crt-v0.2.1-kubernetes-universal-helm.tgz`, `ai-crt-v0.2.1-kubernetes-universal-manifests.tar.gz` |
| SBOM / integrity | `ai-crt-v0.2.1-sbom.spdx.json`, `SHA256SUMS`, `latest.json`, optional `SHA256SUMS.sig` / `.pem` |

Consistent signing across releases:

- Android: keep the same keystore in the `AI_CRT_ANDROID_KEYSTORE_BASE64`,
  `AI_CRT_ANDROID_STORE_PASSWORD`, `AI_CRT_ANDROID_KEY_ALIAS` and
  `AI_CRT_ANDROID_KEY_PASSWORD` repository secrets so every APK/AAB is signed
  with one key; without them the workflow emits a debug-signed APK.
- Checksums: optionally set `COSIGN_PRIVATE_KEY` and `COSIGN_PASSWORD` to sign
  `SHA256SUMS` with the same key for every release.
- Windows Authenticode, macOS notarization and Apple/HarmonyOS store signing
  require their vendor certificates and are not configured by default.

### Local release automation

On Windows with the two configured WSL distributions, the local pipeline runs
Web/Rust quality gates, builds Windows x64 and Linux x86_64/aarch64 bundles
(including `.deb`/`.rpm` when the tooling is installed), builds and exports the
Linux amd64 Docker image, packages Helm and raw Kubernetes manifests, runs the
WebSocket/Telnet/host-key/browser smoke suite and `ai-crt rdp doctor`, and
writes `release-manifest.json`, `latest.json` plus `SHA256SUMS`. When JDK 17,
Android NDK (with cargo-ndk), Gradle 8.9 and Android SDK 35 are detected, it also builds the
Android debug APK with the embedded gateway for all four ABIs:

```powershell
.\tools\build-local.ps1 -Version 0.2.1 -RdpAgentExe .\path\to\ironrdp-agent.exe
```

Available switches are `-SkipQuality`, `-SkipWindows`, `-SkipWsl`,
`-SkipDocker`, `-SkipAndroid`, and `-SkipSmoke`; use
`-AndroidGatewayUrl https://gateway.example.com` for a non-local Android
endpoint. The script replaces `dist\local` on each run and keeps local objects,
logs, browser profiles, and scratch data under the ignored `target`/`data`
directories.

## Deployment modes

### Web mode (headless server for browsers on other machines)

`ai-crt serve` is a headless server: it exposes an HTTP/WebSocket port and does
not open a local GUI. Other machines use the browser as the client:

```bash
export AI_CRT_AUTH_TOKEN="$(openssl rand -base64 48)"   # required for non-loopback binds
ai-crt serve --bind 0.0.0.0:8787 --web-root /usr/share/ai-crt/web
# browse from any machine: http://<server-ip>:8787
```

The gateway refuses to bind a non-loopback address unless `AI_CRT_AUTH_TOKEN`
is configured, or the explicit `--allow-insecure-public` development override
is passed. Always terminate TLS before accepting SSH passwords or gateway
tokens over untrusted networks.

Docker:

```bash
docker run --rm -p 8787:8787 \
  -e AI_CRT_AUTH_TOKEN="$AI_CRT_AUTH_TOKEN" \
  ghcr.io/lucky95270/ai-crt:v0.2.1
```

Docker Compose (offline image archives: `docker load -i ai-crt-v0.2.1-linux-amd64-docker.tar.gz`):

```bash
AI_CRT_IMAGE=ghcr.io/lucky95270/ai-crt:v0.2.1 \
AI_CRT_AUTH_TOKEN="$AI_CRT_AUTH_TOKEN" \
docker compose -f deploy/docker/compose.yaml up -d
```

Helm (`ai-crt-v0.2.1-kubernetes-universal-helm.tgz`):

```bash
helm upgrade --install ai-crt ai-crt-v0.2.1-kubernetes-universal-helm.tgz \
  --namespace ai-crt --create-namespace \
  --set auth.token="$AI_CRT_AUTH_TOKEN"
```

Raw Kubernetes manifests (`ai-crt-v0.2.1-kubernetes-universal-manifests.tar.gz`
or `deploy/k8s/base`):

```bash
kubectl create namespace ai-crt
kubectl -n ai-crt create secret generic ai-crt-auth --from-literal=token="$AI_CRT_AUTH_TOKEN"
kubectl -n ai-crt apply -k deploy/k8s/base
```

### Desktop mode and client settings

On Windows the zip contains **`AI CRT.exe`** — a native window application
(WebView2; WKWebView on macOS, built from `apps/ai-crt/src/gui.rs` as
`ai-crt-gui`). Double-clicking it starts the embedded gateway on loopback and
shows the full UI in its own application window — no console window and no
external browser required. `ai-crt-desktop.cmd` prefers `AI CRT.exe` and falls
back to `ai-crt.exe desktop`. `ai-crt.exe` launched without arguments (or
`ai-crt desktop`) still starts the gateway and opens the default browser, and
`ai-crt serve` remains the headless server for other machines. The default port
is `8787`; a busy default/config port falls back to the next free loopback port
while an explicit `--port`/`--bind` reports the conflict.

Every client supports enabling/disabling the web service and choosing its port:

| Client | Enable / disable | Web port |
| --- | --- | --- |
| Windows (native window `AI CRT.exe`) / macOS (`ai-crt-gui`) | open/close the app window; `ai-crt config set web.enabled true\|false` controls the no-argument gateway launch | `ai-crt config set web.port <1024-65535>`, `ai-crt-gui --port <port>`, `ai-crt desktop --port <port>` |
| Windows exe / CLI | `ai-crt config set web.enabled true\|false`; `ai-crt desktop` | `ai-crt config set web.port`, `ai-crt desktop --port`, `ai-crt serve --port` |
| Linux systemd service | `systemctl enable --now ai-crt` / `systemctl disable --now ai-crt` | `AI_CRT_BIND` in `/etc/ai-crt/ai-crt.env` or `--port` in the unit |
| Docker / Kubernetes / Helm | container restart policy / `replicas` / `helm uninstall` | `AI_CRT_BIND`, service `port`, Helm `service.port` |
| Android | in-app ⚙ settings: “启用内置 Web 服务” switch (stops/starts the embedded gateway process) | in-app ⚙ settings: Web port field (1024–65535, default 8787) |
| iOS | in-app ⚙ settings: gateway on/off (“关闭网关”) | in-app ⚙ settings: host + port (default `127.0.0.1:8787` runs the embedded gateway in-process on the device; another host connects to a remote gateway) |
| Web PWA / HarmonyOS PWA | served by the gateway; stop/start the gateway to disable | configured on the gateway (`--port` / `AI_CRT_BIND`) |

The Android app is a complete program: it bundles the full web UI
(`assets/web/`) and the Rust gateway cross-compiled for `arm64-v8a`,
`armeabi-v7a`, `x86_64` and `x86` (`lib/<abi>/libaicrt.so`), starts it on
`127.0.0.1:<port>` on launch, and shows the settings screen when the service is
disabled. The iOS app is also self-contained: it bundles the web UI
(`web/`) and `libai_crt_mobile.a` (the Rust gateway compiled for
`aarch64-apple-ios` with a C ABI from `crates/ai-crt-mobile`), runs it
in-process on `127.0.0.1:<port>` by default, and falls back to the bundled
offline UI when the gateway is disabled. Linux packages install a systemd unit
(`ai-crt.service`, `DynamicUser=yes`, loopback by default) and an
`/etc/ai-crt/ai-crt.env` configuration file.

On Windows, packages are unsigned: if SmartScreen shows a warning for the
downloaded zip, choose “More info → Run anyway”.

### Feature parity status

`ai-crt` is a clean-room implementation and continues to close the gap toward
SecureCRT/SecureFX 9.6.3. Implemented today: SSH2 (password/public key,
host-key pinning), SFTP, SCP, Telnet, RDP (bundled `ironrdp-agent`), local demo
shell, saved sessions and known hosts, browser UI/PWA, native desktop window,
Android and iOS apps with embedded gateway, systemd/deb/rpm, Docker/Compose,
Kubernetes and Helm, auto-update feed, and desktop/mobile give the UI the same
terminal and SFTP core. Still in progress (tracked in
[`docs/feature-parity.md`](docs/feature-parity.md)): broader terminal
emulations (VT/ANSI/SCO/Wyse), serial and local PTY transports, FTP/FTPS/
WebDAV/S3 transports, SSH local/remote/dynamic forwarding and ProxyJump,
scripting runtime, keyboard mapping, logging/recording, Zmodem, and the full
session-manager UI.

### WSL fleet verification

All WSL subsystems and their fixed dual-stack addresses were verified with
`ai-crt v0.2.1` (gateway WebSocket terminal + SFTP + host-key pinning, and CLI
`scp`/`sftp` over IPv4 and IPv6): `wsl-node11` `10.200.0.11` / `fd00:200::11`,
`wsl-node12` `10.200.0.12` / `fd00:200::12`, `wsl-node13` `10.200.0.13` /
`fd00:200::13` (aarch64 emulated); `docker-desktop` is not a node. Full table
and results: [`docs/verification/wsl-fleet-2027-01-01.md`](docs/verification/wsl-fleet-2027-01-01.md).

## Workspace

```text
apps/ai-crt/               production binary and CLI (serve, desktop, rdp, sftp, scp, update)
crates/ai-crt-terminal/    VT/ANSI screen state machine
crates/ai-crt-protocol/    versioned wire types
crates/ai-crt-store/       atomic profiles and persistent known-host store
crates/ai-crt-update/      release feed client for automatic update checks
crates/ai-crt-ssh/         SSH2 terminal transport
crates/ai-crt-telnet/      RFC 854 Telnet transport and option negotiation
crates/ai-crt-server/      Axum HTTP/WebSocket gateway and demo shell
packaging/linux/           .deb and .rpm package builders
web/                       Vue 3 + xterm.js client
mobile/android/            ABI-independent native WebView shell
mobile/harmony/            HarmonyOS PWA path and native HAP boundary
mobile/ios/                WKWebView shell and XcodeGen specification
deploy/                    Docker, Helm, Kubernetes, systemd, desktop launchers
docs/                      architecture, feature parity, release design, verification
tools/                     release manifest, smoke tests, local pipeline
```

## Security and legal boundary

- Never commit passwords, private keys, session tokens, browser cookies, or
  activation material.
- Host-key verification is mandatory in strict mode; trust-on-first-use must
  be an explicit user decision. RDP server certificates must be explicitly
  trusted by SHA-256 fingerprint.
- The project is licensed under Apache-2.0. Clean-room interoperability does
  not authorize copying third-party copyrighted assets or trademarks.
