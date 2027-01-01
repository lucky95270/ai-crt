# ai-crt

`ai-crt` is an independent, clean-room remote terminal and file-transfer
platform written in Rust and TypeScript. The project targets native desktop and
mobile shells, bare-metal binaries, browsers, OCI containers, Kubernetes, and
Helm deployments.

The reference package in `原始便捷包/` is local working material only. It is
excluded from Git and from every build artifact. `ai-crt` does not contain or
execute its binaries, license-bypass components, trademarks, icons, fonts, or
proprietary resources.

## Current milestone

The repository currently contains a runnable foundation, not a finished
SecureCRT/SecureFX feature-parity claim:

- Rust VT/ANSI terminal state machine with cursor controls, SGR color,
  alternate screen, scrollback, Unicode width, and resize handling.
- Versioned 16-byte binary WebSocket protocol with bounded payloads.
- SSH2 password and OpenSSH/PKCS#8 public-key authentication, host-key
  fingerprint enforcement, persistent known-host verification after first use,
  PTY/shell channel, resize, keepalive, and streamed input/output using
  `russh`.
- SFTP directory browsing, metadata, temporary-file upload with rename, and
  bounded 64 MiB direct browser download/upload over the same SSH connection.
- Basic RFC 854 Telnet with echo/SGA/NAWS/terminal-type negotiation, bounded
  subnegotiation parsing, and the same browser terminal pipeline.
- Axum gateway with health/info APIs, authenticated WebSocket sessions, public
  bind protection, origin checks, atomic session-profile persistence with
  import/export, and a local demo shell.
- Responsive Vue 3 + xterm.js browser terminal with strict or trust-on-first-use
  host-key policies, saved session profiles with import/export, pinned host-key
  management, and no credential persistence.
- CLI subcommands for saved-session and known-host management plus
  non-interactive SFTP transfers (`ls`, `stat`, `mkdir`, `rm`, `mv`, `get`,
  `put`) with persistent host-key verification and optional JSON output.
- Installable PWA shell plus thin Android and iOS HTTPS WebView clients. The
  Android shell has no native libraries and therefore runs across ARM and x86
  Android ABIs.
- Docker, Compose, multi-architecture Buildx/Bake, Helm, raw Kustomize,
  systemd, GitHub Actions CI, and release scaffolding.

The detailed gap matrix is in
[`docs/feature-parity.md`](docs/feature-parity.md), and the production target
architecture is in [`docs/architecture.md`](docs/architecture.md).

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

The same binary manages local state and performs non-interactive SFTP
transfers. Saved profiles never contain passwords, private keys, or
passphrases:

```bash
ai-crt profiles --store data/profiles.json list
ai-crt profiles --store data/profiles.json export > sessions.json
ai-crt profiles --store data/profiles.json import sessions.json --replace

ai-crt known-hosts --store data/known_hosts.json list
ai-crt known-hosts --store data/known_hosts.json forget example.com --port 2222

# The first connection must pin the host key with --accept-new or
# --fingerprint SHA256:...; later commands reuse the stored pin.
AI_CRT_SSH_PASSWORD=... ai-crt sftp --host example.com --user ops --accept-new ls /srv
AI_CRT_SSH_PASSWORD=... ai-crt sftp --host example.com --user ops put ./app.tar.gz /srv/app.tar.gz
AI_CRT_SSH_PASSWORD=... ai-crt sftp --host example.com --user ops get /srv/report.csv ./report.csv

# SCP transfers single regular files through the remote scp command.
AI_CRT_SSH_PASSWORD=... ai-crt scp --host example.com --user ops put ./report.csv /srv/report.csv
AI_CRT_SSH_PASSWORD=... ai-crt scp --host example.com --user ops get /srv/report.csv ./report.csv

# Compare the running version with a release update feed (latest.json).
ai-crt update check --feed https://github.com/lucky95270/ai-crt/releases/latest/download/latest.json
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
and publishes:

| Target | Artifacts |
| --- | --- |
| Web client | `ai-crt_<ver>_web_pwa.tar.gz` (PWA bundle embedded in every binary) |
| Linux x86_64 / aarch64 | `tar.gz` bundle, `.deb`, `.rpm` (systemd unit included) |
| Windows x86_64 / aarch64 | `ai-crt_<ver>_windows_<arch>.zip` |
| macOS | `ai-crt_<ver>_macos_universal.tar.gz` (x86_64 + arm64 via `lipo`) |
| Android | universal APK (and AAB when release signing is configured) |
| iOS | unsigned `xcarchive` zip |
| HarmonyOS | `ai-crt_<ver>_harmony_pwa.tar.gz` (native HAP needs DevEco SDK) |
| Containers | `ghcr.io/lucky95270/ai-crt:<tag>` and `:latest` (amd64 + arm64 manifest list) |
| Helm / SBOM | `ai-crt-<ver>.tgz`, `sbom.spdx.json` |
| Integrity | `SHA256SUMS`, `latest.json`, optional `SHA256SUMS.sig` / `.pem` |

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
Web/Rust quality gates, builds Windows x64 and Linux x86_64/aarch64 packages
(including `.deb`/`.rpm` when the tooling is installed), builds and exports the
Linux amd64 Docker image, packages Helm, runs the WebSocket/Telnet/browser
smoke suite, and writes `release-manifest.json`, `latest.json` plus
`SHA256SUMS`. When JDK 17, Gradle 8.9, and Android SDK 35 are detected, it also
builds the ABI-independent Android debug APK:

```powershell
.\tools\build-local.ps1 -Version 0.2.0-local
```

Available switches are `-SkipQuality`, `-SkipWindows`, `-SkipWsl`,
`-SkipDocker`, `-SkipAndroid`, and `-SkipSmoke`; use
`-AndroidGatewayUrl https://gateway.example.com` for a non-local Android
endpoint. The script replaces `dist\local` on each run and keeps local objects,
logs, browser profiles, and scratch data under the ignored `target`/`data`
directories.

## Public deployments

The gateway refuses to bind a non-loopback address unless
`AI_CRT_AUTH_TOKEN` is configured, or the explicit
`--allow-insecure-public` development override is passed. Always terminate TLS
before accepting SSH passwords or gateway tokens over untrusted networks.

```bash
export AI_CRT_AUTH_TOKEN="$(openssl rand -base64 48)"
docker compose -f deploy/docker/compose.yaml up --build
```

Helm:

```bash
helm upgrade --install ai-crt deploy/helm/ai-crt \
  --namespace ai-crt --create-namespace \
  --set auth.token="$AI_CRT_AUTH_TOKEN"
```

## Workspace

```text
apps/ai-crt/               production binary and CLI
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
deploy/                    Docker, Helm, Kubernetes, systemd
docs/                      architecture, feature parity, release design
```

## Security and legal boundary

- Never commit passwords, private keys, session tokens, browser cookies, or
  activation material.
- Host-key verification is mandatory in strict mode; trust-on-first-use must
  be an explicit user decision.
- The project is licensed under Apache-2.0. Clean-room interoperability does
  not authorize copying third-party copyrighted assets or trademarks.
