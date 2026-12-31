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
- SSH2 password authentication, host-key fingerprint enforcement, PTY/shell
  channel, resize, keepalive, and streamed input/output using `russh`.
- SFTP directory browsing, metadata, temporary-file upload with rename, and
  bounded 64 MiB direct browser download/upload over the same SSH connection.
- Axum gateway with health/info APIs, authenticated WebSocket sessions, public
  bind protection, origin checks, and a local demo shell.
- Responsive Vue 3 + xterm.js browser terminal with strict or trust-on-first-use
  host-key policies and no credential persistence.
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
crates/ai-crt-ssh/         SSH2 terminal transport
crates/ai-crt-server/      Axum HTTP/WebSocket gateway and demo shell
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
