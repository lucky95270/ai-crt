# ai-crt Production Architecture

## 1. Scope and boundaries

`ai-crt` is an independent, clean-room remote terminal and file-transfer platform.
It provides SSH, terminal emulation, file transfer, web access, native clients,
and on-premises or cloud deployment. It does not copy proprietary source,
strings, icons, fonts, binaries, trademarks, configuration formats, or license
mechanisms from the reference package.

The supplied `Activator.exe`, `vkeygen.exe`, `LicenseHelper.exe`, and related
license-bypass material are outside the build and test boundary. Behavioral
comparison is limited to lawfully observed, user-facing capabilities and
documented I/O. Obsolescent and unsafe protocols such as SSH1 are intentionally
not implemented.

The architecture optimizes for:

1. One Rust protocol, terminal, session, and transfer core across all targets.
2. Low-latency interactive input and output over WebSocket with bounded memory.
3. Safe defaults: host-key verification, encrypted secrets, least privilege,
   auditable actions, and no credential leakage to the browser.
4. A small single-binary deployment and a path to highly available Kubernetes.
5. Reproducible, signed multi-architecture builds with generated SBOMs.

## 2. System context

```mermaid
flowchart LR
    Browser[Browser PWA / Embedded WebView]
    Desktop[Desktop shell: Tauri + native core]
    Mobile[Android / iOS / HarmonyOS shell]
    CLI[ai-crt CLI]
    Gateway[Axum API + WebSocket Gateway]
    Worker[Session Worker]
    Agent[Outbound Connector Agent]
    Target[SSH / Telnet / Serial / File Servers]
    DB[(SQLite or PostgreSQL)]
    Redis[(Redis leases and pubsub)]
    Obj[(S3-compatible object storage)]
    KMS[KMS / Vault / OS Keychain]

    Browser -->|HTTPS + WSS| Gateway
    Desktop -->|local core or WSS| Gateway
    Mobile -->|native core or WSS| Gateway
    CLI -->|HTTPS + WSS| Gateway
    Gateway -->|internal mTLS stream| Worker
    Worker --> Target
    Agent -->|outbound mTLS tunnel| Worker
    Agent --> Target
    Gateway --> DB
    Worker --> DB
    Gateway --> Redis
    Worker --> Redis
    Worker --> Obj
    Worker --> KMS
```

The browser is never trusted with reusable server credentials. It receives only
short-lived, bound session tickets and protocol frames. The server or connector
agent owns target transports and terminal state.

## 3. Runtime roles

One executable, `ai-crt`, supports four roles. Roles are selected by
subcommands and can co-exist in a development process.

- `ai-crt server`: embedded web UI, REST API, static assets, and WebSocket edge.
- `ai-crt worker`: protocol adapters, terminal state actors, transfer engine.
- `ai-crt agent`: outbound-only connector for private networks and resilient
  target sessions.
- `ai-crt cli`: local terminal client, administration, import/export, and
  diagnostics.

Development and single-node installations run all server-side roles in one
process with SQLite and the local filesystem. Multi-node deployments separate
the gateway, worker, database, Redis, object storage, and KMS.

## 4. Rust workspace and dependency direction

The workspace uses a ports-and-adapters layout. Domain and protocol crates do
not depend on Axum, SQLx, Tauri, or platform shells.

```text
Cargo.toml
crates/
  ai-crt-model/          # IDs, session profile, policy, normalized errors
  ai-crt-protocol/       # versioned wire envelopes, codec, schema generation
  ai-crt-terminal-core/  # headless VT/xterm state machine and screen model
  ai-crt-session-core/   # session actor, state machine, replay ring, flow control
  ai-crt-ports/          # transport, repository, secret, object-store traits
  ai-crt-transport-ssh/  # SSH2, SFTP, SCP, forwarding, host-key verification
  ai-crt-transport-net/  # Telnet, Telnet/TLS
  ai-crt-transport-serial/
  ai-crt-transfer/       # file protocols, queues, resume, conflict policies
  ai-crt-policy/         # RBAC/ABAC, authorization decisions, tenant scope
  ai-crt-auth/           # OIDC, OAuth2, WebAuthn, mTLS, local bootstrap
  ai-crt-secrets/        # KMS/Vault/keychain adapters and envelope encryption
  ai-crt-storage/        # SQLite/PostgreSQL repositories, migrations, leases
  ai-crt-objectstore/    # local FS and S3-compatible recording storage
  ai-crt-audit/          # append-only events, manifests, hash chain, export
  ai-crt-gateway/        # Axum routes, WS bridge, authn, rate limits, metrics
  ai-crt-agent/          # connector enrollment, tunnel, local discovery
  ai-crt-observability/  # tracing, OTel, Prometheus, redaction
  ai-crt-testkit/        # fixtures, protocol peers, deterministic clock
apps/
  ai-crt/                # production binary and role wiring
  ai-crt-desktop/        # Tauri desktop shell
  ai-crt-mobile/         # thin Android/iOS/HarmonyOS shells and bindings
web/
  ai-crt-web/            # Vue 3 + TypeScript + Vite + Pinia
deploy/
  docker/
  helm/ai-crt/
  k8s/
  systemd/
  packaging/
docs/
```

Required dependency direction:

```mermaid
flowchart LR
    model --> protocol
    model --> terminal
    protocol --> session
    terminal --> session
    model --> ports
    ports --> ssh
    ports --> net
    ports --> serial
    ssh --> transfer
    net --> transfer
    serial --> transfer
    session --> gateway
    policy --> gateway
    auth --> gateway
    secrets --> gateway
    storage --> gateway
    ssh --> agent
    session --> agent
    audit --> gateway
```

`ai-crt-terminal-core` is `no_std`-friendly where practical and has no timer,
filesystem, socket, or UI dependency. It must compile to native and
`wasm32-unknown-unknown`. Terminal input and output are byte streams at this
layer; rendering and transport stay outside.

## 5. Protocol and wire design

### 5.1 Control and data planes

- REST/JSON is used for low-frequency administration: authentication, session
  profiles, policy, inventory, and audit queries.
- Interactive terminal data uses binary WebSocket frames. A later release may
  add WebTransport/HTTP3 behind the same logical protocol.
- File data uses resumable HTTPS streams. Progress and commands use the session
  WebSocket or a small event stream.
- Internal gateway-to-worker traffic uses HTTP/2 or gRPC streaming with mTLS.

All wire types are declared once and generated for Rust and TypeScript using
Protobuf or a schema-first codec. No hand-written JSON parser handles PTY data.

### 5.2 Binary envelope

Every interactive frame has a fixed 16-byte header:

```text
version:u8 | kind:u8 | flags:u16 | stream_id:u32 | seq:u32 | length:u32
```

`length` is capped by negotiated limits. Payloads are binary. Initial message
kinds include:

- `HELLO`, `HELLO_ACK`, `ERROR`
- `PTY_INPUT`, `PTY_OUTPUT`, `PTY_RESIZE`
- `FLOW_CREDIT`, `ACK`, `PING`, `PONG`
- `SESSION_STATE`, `CONTROL_GRANT`, `CONTROL_REVOKE`
- `TRANSFER_COMMAND`, `TRANSFER_PROGRESS`

Input frames have idempotency keys at session scope. Output frames are ordered
per stream. Reconnect resumes from the last acknowledged sequence within a
bounded replay ring; a gap sends a checkpoint instead of silently dropping
bytes.

### 5.3 Latency and backpressure

- Use `TCP_NODELAY` on SSH, agent tunnels, and accepted WSS sockets.
- Coalesce output in a bounded queue, flushing at 16 MiB/s, 32 KiB, or 10 ms,
  whichever occurs first.
- Apply per-session, per-user, and per-tenant credit windows. A slow browser
  must not make the SSH target allocate unbounded memory.
- Terminal state and replay buffers live on the owning worker/agent. Suggested
  defaults are 128 KiB wire replay, 2 MiB pending queue, and configurable
  scrollback (10,000 lines by default).
- The client sends a resize event only after the viewport is stable. Resize is
  serialized with input in the same actor to avoid races.

Measurable targets, excluding target-side execution:

- Same-region p95 keystroke-to-echo: <= 100 ms.
- LAN p95 keystroke-to-echo: <= 50 ms.
- Session-control API p95: <= 200 ms.
- No unauthenticated or cross-tenant session lookup is possible by ID.

## 6. Session actor model

Each active remote terminal is an actor with a single owner inside a worker.
The actor serializes connection state, transport events, PTY input, resize,
control grants, and persistence.

```mermaid
stateDiagram-v2
    [*] --> Authorizing
    Authorizing --> Connecting
    Connecting --> Connected: host verified + auth succeeded
    Connecting --> Failed: timeout / auth / host-key error
    Connected --> Detached: all clients gone
    Detached --> Connected: client resumes within TTL
    Detached --> Closing: TTL expired
    Connected --> Reconnecting: transport drop
    Reconnecting --> Connected: resumable transport restored
    Reconnecting --> Failed: retry budget exhausted
    Connected --> Closing: explicit close
    Failed --> Closing
    Closing --> [*]
```

The actor owns:

- The transport handle and negotiated protocol state.
- The terminal-core instance and screen checkpoints.
- Bounded input/output channels and replay sequence numbers.
- Read-only/controlling viewer roles for collaboration.
- Recording metadata and asynchronous audit events.
- Timers for keepalive, detached TTL, reconnect backoff, and idle expiry.

Transport adapters expose traits such as `TerminalTransport`,
`ForwardingTransport`, and `FileTransport`. Test doubles implement the same
traits; integration tests do not require real SSH or cloud accounts.

## 7. Protocol adapters

### 7.1 SSH and port forwarding

The baseline adapter is pure Rust (`russh` plus a vetted SFTP implementation)
to reduce cross-compilation friction. Algorithm negotiation is explicit and
configurable by policy. Modern defaults reject SHA-1 MACs, small DH groups,
SSH1, and known-broken ciphers. Host-key verification is mandatory in production
and uses a database-backed known-hosts store with approval workflow.

Supported baseline:

- Password, keyboard-interactive, public-key, certificate, and agent auth.
- OpenSSH and PKCS#8 private keys; hardware/PKCS#11 is a later adapter.
- Local, remote, and dynamic port forwarding.
- Keepalive, jump-host chains, bounded reconnect, and X11 only after explicit
  policy enablement.

Private keys are resolved through `SecretProvider` on the worker or agent. They
are never serialized in session DTOs, metrics, traces, or browser state.

### 7.2 Telnet and serial

Telnet includes RFC 854 negotiation, NAWS, and optional TLS with the same host
verification policy. Serial uses `serialport` in a server-side local agent or
native client. Cloud workers do not expose host `/dev` or Windows COM ports by
default.

### 7.3 Terminal emulation

The emulator is split into parser, screen model, and renderer:

- Parser uses a proven low-level state machine such as `vte`; the screen model
  owns cursor, modes, tabs, charset sets, scroll regions, attributes, width,
  OSC handling, and scrollback.
- Priority profiles are xterm/VT220/VT100, Linux/ANSI, then legacy device
  profiles. A profile matrix drives conformance tests.
- Unicode width, combining marks, grapheme boundaries, CJK double-width, IME,
  bracketed paste, mouse reporting, and 24-bit color are first-class.
- OSC clipboard and hyperlink behavior are policy controlled.

The web client starts with a renderer adapter around a mature browser terminal
component to reduce risk, while the Rust core is compiled to WebAssembly for
offline/local execution and parity tests. Both paths must pass one shared byte
fixture corpus. A later renderer can replace the browser adapter without
changing server semantics.

### 7.4 File transfer

`FileTransport` is a capability-aware abstraction. Baseline adapters are SFTP,
SCP, FTP/FTPS, WebDAV, and HTTPS. S3 uses a separate optional adapter. Each
adapter declares capabilities: resume, checksum, rename, permissions, symlink
policy, and atomic replace.

The transfer service provides:

- Persistent queue, bounded concurrency, cancellation, retry with jitter.
- Chunked resume and optional checksum verification.
- Conflict policies: ask, overwrite, rename, skip, newer-wins.
- Site sync manifests, include/exclude filters, and dry-run preview.
- Path normalization and symlink-escape prevention at both ends.
- Backpressure and bandwidth limits per transfer, user, and tenant.

Large payloads move as encrypted streams. If an S3-compatible object store is
configured for staging, multipart upload uses short-lived scoped URLs; otherwise
the worker streams directly through the gateway.

## 8. Security architecture

### 8.1 Trust boundaries and authentication

- Users authenticate with OIDC/OAuth2 plus WebAuthn, mTLS, or local accounts in
  small self-hosted mode. Local bootstrap tokens expire after first use.
- Connector agents enroll with a one-time code, then authenticate with mTLS
  client certificates. Certificates rotate automatically and can be revoked.
- A single-use WebSocket ticket is bound to tenant, user, session, origin, and
  short TTL. Session cookies are `HttpOnly`, `Secure`, `__Host-` scoped, and
  `SameSite=Strict`; a separate short-lived OAuth state cookie may use
  `SameSite=Lax` when the identity-provider redirect requires it.
- RBAC controls actions; ABAC adds tenant, host group, environment, time, and
  session-label constraints. Authorization is checked on every command, not
  only when opening a socket.

### 8.2 Secrets and cryptography

- Session profiles store `credential_ref`, never clear secret values.
- Envelope encryption uses a tenant-scoped data key and an external KEK from
  KMS, Vault, or an OS keychain in local mode. Ciphertext is bound with AAD to
  tenant, record ID, and key version.
- At-rest encryption covers credentials, private keys, audit attachments, and
  recordings. TLS 1.2 is a compatibility fallback; TLS 1.3 is preferred.
- The gateway does not log terminal input/output. Control-plane logs use
  structured redaction and never include tokens or file contents.

### 8.3 Isolation and application hardening

- WebSocket Origin validation, CSRF protection, strict CSP, COOP/CORP, frame
  denial, and no wildcard CORS by default.
- Bounded frame sizes, command rates, session counts, file sizes, and tenant
  quotas to prevent memory and disk exhaustion.
- Rust code denies warnings in CI where practical and avoids `unsafe`; any
  `unsafe` requires a documented safety invariant and review.
- Linux containers run non-root, read-only root filesystem, dropped
  capabilities, `RuntimeDefault` seccomp, and optional AppArmor/SELinux.
- Outbound agent connections use allowlisted destinations and explicit proxy
  settings. Server-side request forgery guards apply to S3, WebDAV, and SMTP-like
  integrations.

## 9. Data and persistence

### 9.1 Stores

- Single-node default: SQLite in WAL mode for metadata; local encrypted folder
  for objects and recordings.
- Multi-node: PostgreSQL for authoritative metadata and object storage for
  recordings/staging. Redis is optional for leases, rate limits, and notification
  fan-out; PostgreSQL remains the source of truth.
- Do not share one SQLite file across pods or replicas. SQLite mode is explicitly
  a single-replica topology.

Core tables/entities include tenants, users, identities, roles, host groups,
session profiles, credential metadata, known host keys, active session leases,
transfers, recording manifests, and append-only audit events.

Schema migrations are forward-only SQLx migrations with preflight checks,
backup verification, and a documented rollback strategy. Destructive migrations
require an explicit maintenance gate.

### 9.2 Recording and audit

Audit metadata and terminal recordings are separate. A recording manifest pins
tenant, session, format version, encryption key version, chunk hashes, start/end
time, and retention class. Upload is asynchronous and resumable. Audit events
form a per-tenant hash chain and can export as JSONL or OTLP without copying
terminal payloads unless policy permits it.

Retention jobs are leader-elected and expose dry-run previews. Deletion is
tombstoned first and physically purged only after retention policy checks.

## 10. High availability and scaling

### 10.1 Single-node baseline

One binary embeds the web UI and serves API/WSS, session workers, SQLite, and
local storage. This is the recommended first production mode because it has no
distributed coordination failure modes.

### 10.2 Multi-node topology

```mermaid
flowchart TB
    LB[L7 Load Balancer]
    GW1[Gateway Pod A]
    GW2[Gateway Pod B]
    W1[Worker Pod 1]
    W2[Worker Pod 2]
    PG[(PostgreSQL primary)]
    R[(Redis Sentinel / managed Redis)]
    S3[(Object storage)]
    A1[Agent]
    A2[Agent]

    LB --> GW1
    LB --> GW2
    GW1 -->|mTLS gRPC stream| W1
    GW1 -->|mTLS gRPC stream| W2
    GW2 -->|mTLS gRPC stream| W1
    GW2 -->|mTLS gRPC stream| W2
    GW1 --> PG
    W1 --> PG
    GW2 --> R
    W1 --> R
    W2 --> S3
    A1 -->|outbound tunnel| W1
    A2 -->|outbound tunnel| W2
```

Gateway replicas are stateless apart from connection caches. A session lease in
PostgreSQL or Redis assigns one worker. The gateway discovers the owner and
bridges WebSocket frames over an internal mTLS stream, so no user-facing sticky
session is required. A leader-elected reconciler expires leases and cleans
orphaned transfers.

Agent-owned sessions provide the strongest resumability: the agent keeps the
target SSH/SFTP transport while a worker fails, then reattaches to another
worker. Worker-owned direct sessions cannot survive worker loss; clients
receive an explicit `TRANSPORT_LOST` state and may reconnect. The product must
not claim seamless migration of an in-flight SSH stream after process loss.

Asynchronous replication/backups are required for PostgreSQL and object storage.
Helm should default to one replica when SQLite/local storage is selected and
fail validation if `replicaCount > 1` without PostgreSQL, shared storage, and
Redis configuration.

## 11. Observability and operations

- Structured tracing with request, tenant, session, and agent correlation IDs.
- Metrics: active sessions, connection latency, output queue depth, dropped
  frames, replay/checkpoint counts, transfer throughput/retries, auth failures,
  lease conflicts, and storage lag.
- Metrics never include destination credentials or terminal contents.
- Liveness/readiness/startup probes, graceful drain, and session TTL shutdown.
- OpenTelemetry traces for control-plane calls and internal RPCs; interactive
  data is represented only with size and timing spans.
- A redacted support bundle contains versions, effective non-secret config,
  migration state, recent sanitized errors, and dependency health.

## 12. Deployment and packaging

### 12.1 Binary and single-node

- Striped release binary with embedded web assets.
- Linux `tar.gz` and `.deb`/`.rpm`, Windows `zip`/MSIX, macOS `.dmg` and
  notarized app, optional Homebrew formula.
- systemd unit with dynamic user, `NoNewPrivileges`, restricted filesystem, and
  explicit environment file.
- Configuration precedence: CLI flags, environment, config file, defaults.
  Validate unknown keys and fail clearly on unsafe combinations.

### 12.2 Containers

- Multi-stage Dockerfile based on a pinned Rust builder and minimal non-root
  runtime. BuildKit cache mounts reduce rebuild time.
- Multi-architecture images for `linux/amd64` and `linux/arm64`; `linux/arm/v7`
  and `linux/386` are published only if integration tests pass on real runners
  or QEMU.
- OCI labels, deterministic image name, SBOM, Trivy result, Cosign signature,
  and provenance attestation accompany every image.

### 12.3 Kubernetes and Helm

The chart provides Deployment, Service, optional Ingress/Gateway API, HPA, PDB,
ServiceAccount, ConfigMap, Secret reference, NetworkPolicy, and optional worker
and agent components. It supports three modes:

- `standalone`: one Deployment, SQLite, local PVC, replicas fixed to one.
- `ha`: gateway and worker Deployments, PostgreSQL, Redis, and S3-compatible
  storage; no user-facing sticky sessions.
- `agent`: outbound connector Deployment/DaemonSet for private network access.

Helm tests render manifests, validate schemas, run a non-root pod health check,
and verify upgrade/uninstall behavior. Secrets are referenced from an existing
Secret or external secret operator; plaintext credentials do not belong in
`values.yaml`.

### 12.4 Mobile and desktop

- Desktop uses Tauri 2 with the Rust core exposed over IPC and the same Vue
  frontend. Direct local connections bypass the gateway; remote mode uses WSS.
- Android uses a thin Kotlin shell plus Rust JNI/UniFFI bindings. A foreground
  service and notification are required for background session persistence.
  Publish an AAB plus signed APKs for `arm64-v8a`, `armeabi-v7a`, and
  `x86_64`; 32-bit `x86` is an optional legacy emulator target, not a distinct
  requirement from `x64`.
- iOS uses Swift/UniFFI with the Rust core in a static framework. Arbitrary
  binary spawning is prohibited by the OS, so connections are owned by the app
  or a remote gateway. Background execution remains best-effort.
- HarmonyOS uses an ArkTS UIAbility shell and a NAPI C ABI over the Rust core.
  Generic Linux glibc binaries are not installable on HarmonyOS; produce a
  signed `.hap` with the OpenHarmony NDK toolchain and test on an API-level
  device matrix.
- Web/PWA is the common fallback. Mobile WebViews can run the Wasm core, with
  native storage and notification bridges where the WebView is insufficient.

| Target | Rust target / ABI | Primary artifact | Support gate |
| --- | --- | --- | --- |
| Windows x64 | `x86_64-pc-windows-msvc` | MSIX/zip | Native runner |
| Windows ARM64 | `aarch64-pc-windows-msvc` | MSIX/zip | Native device |
| macOS | `x86_64-apple-darwin`, `aarch64-apple-darwin` | notarized DMG | Native runners |
| Linux x64/ARM64 | `x86_64`, `aarch64` Linux GNU/musl | tar/deb/rpm/OCI | Native or QEMU plus smoke test |
| Browser | Wasm32 plus WebSocket | PWA/static bundle | Desktop and mobile browsers |
| Android arm64 | `arm64-v8a` | AAB and APK | Real device |
| Android armv7 | `armeabi-v7a` | APK | Legacy test device |
| Android x86_64 | `x86_64-linux-android` | APK/AAB | Emulator; `x64` and `x86_64` are one ABI |
| Android x86 | `i686-linux-android` | optional APK | Explicit legacy target only |
| iOS | `aarch64-apple-ios`, simulator slices | IPA/framework | Signed macOS runner |
| HarmonyOS | OHOS NDK arm64, optional x86_64 emulator | HAP | Signed OHOS runner/device |

The support gate is part of the release contract. A target is not advertised
as supported merely because `cargo check` succeeds; its install artifact and
critical session flow must pass on the matching runtime.

## 13. Build, test, and release automation

Every release pipeline performs:

1. Formatting, Clippy, unit tests, property tests, protocol fuzz targets, and
   dependency/license audit.
2. Deterministic terminal conformance fixtures and golden screen snapshots.
3. Golden-path integration tests against containerized OpenSSH/SFTP and
   protocol test peers.
4. Native build matrices:
   - Linux: `x86_64`, `aarch64`, optional `armv7` and `riscv64`.
   - Windows: `x86_64`, optional `aarch64`, legacy `i686`.
   - macOS: `x86_64`, `aarch64`, and universal bundle.
   - Android: `arm64-v8a`, `armeabi-v7a`, `x86_64`.
   - HarmonyOS: `arm64-v8a`, optional `x86_64` emulator.
   - iOS: `arm64` device and simulator slices.
5. Multi-arch containers with Buildx, QEMU smoke tests, and hardware runs where
   available.
6. Packaging, checksum manifest, CycloneDX SBOM, dependency scanning, Sigstore
   signing, and GitHub provenance attestation.
7. Staged publish to a GitHub release or package registry, followed by smoke
   installation from the published artifact.

Self-hosted runners are mandatory for iOS signing, HarmonyOS/HAP signing, and
any hardware serial tests. Third-party action pins are committed by SHA.

## 14. Delivery phases and acceptance gates

### Phase 0: Foundation and security baseline

Deliverables: workspace, wire schema, model, storage schema, configuration,
observability baseline, threat model, CI skeletons, local Docker Compose.

Acceptance: clean build with warnings denied; unit tests; fuzzed frame decoder;
secrets absent from logs/API; reproducible config validation.

### Phase 1: First usable single-node product

Deliverables: Axum gateway, session actor, SSH2/SFTP adapter, VT/xterm terminal
core, Vue browser UI, CLI, SQLite, local encryption, raw Linux/Windows/macOS
binaries, Docker image, standalone Helm chart.

Acceptance: connect to OpenSSH with password and key; interactive editing with
Unicode/IME and resize; SFTP upload/download/resume; host-key mismatch blocks
connection; session resume works within the replay window; p95 latency target
passes on a controlled LAN; non-root container and Helm smoke test pass.

### Phase 2: Production and private-network operation

Deliverables: outbound connector agent, Telnet/TLS, serial through agent,
forwarding, recording, OIDC/WebAuthn, RBAC/ABAC, PostgreSQL, object storage,
HA gateway/worker, audit export, Kubernetes hardening.

Acceptance: agent survives gateway restart and reattaches; worker failure has
an explicit tested behavior; RBAC denial tests; cross-tenant isolation tests;
backup/restore drill; load test with bounded memory; vulnerability and SBOM
gates.

### Phase 3: Cross-platform clients and broader file protocols

Deliverables: Tauri desktop, PWA/Wasm packaging, Android AAB/APKs, iOS IPA,
HarmonyOS HAP, FTP/FTPS/WebDAV/SCP and optional S3 adapters, transfer queue and
site sync.

Acceptance: real-device smoke tests per target; signature/notarization checks;
background-service behavior documented and tested where OS permits; ABI and
TLS interoperability tests; mobile memory/thermal checks; accessibility audit.

### Phase 4: Compatibility expansion and operations

Deliverables: legacy terminal profiles, jump chains, hardware-key adapters,
session collaboration, configuration import/export, localization, operational
dashboards, upgrade/rollback automation.

Acceptance: feature-parity matrix has evidence for every claimed item; every
unsupported feature is explicitly marked; upgrade and rollback rehearsed;
disaster recovery and retention policies verified.

## 15. Key architecture decisions and trade-offs

1. **Rust core instead of per-platform emulators.** Higher initial cost, but one
   parser, protocol, and session model with deterministic behavior across
   native, Wasm, and mobile bindings.
2. **Gateway plus worker separation in HA only.** The single binary stays
   simple and reliable; multi-node deployments pay for a second internal hop to
   gain failover and worker placement.
3. **SQLite for self-hosted simplicity, PostgreSQL for HA.** Avoids pretending
   SQLite is a multi-writer distributed database.
4. **Connector agent for private networks and session resilience.** Requires
   enrollment and certificate lifecycle, but avoids arbitrary inbound network
   exposure and enables recovery after gateway/worker failure.
5. **WebSocket baseline, WebTransport later.** Maximizes browser and proxy
   compatibility. The versioned binary envelope allows transport migration.
6. **Mature browser terminal renderer first, Rust/Wasm second.** Reduces
   first-release emulation risk while a shared conformance corpus converges
   behavior.
7. **No SSH1 and no license bypass.** Security and legal constraints are real
   product boundaries. Compatibility claims must describe supported modern
   behavior, not unsafe legacy features from the reference.
