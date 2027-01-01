# Deployment packages and exact archive names

> 分层构建拓扑与 Web 开关说明见 [`docs/topology.md`](topology.md)。

Every release (tag `v<version>`, for example `v0.2.1`) publishes the same set
of artifacts from the GitHub Actions `release` workflow and from the local
pipeline (`tools/build-local.ps1`). This page lists the exact archive name for
every client platform and every container deployment method.

## Naming standard

```text
ai-crt-v<version>-<platform>-<arch>[-<variant>].<extension>
```

- `v<version>` — semantic version with a leading `v` (`v0.2.1`), matching the
  release tag and `ai-crt --version`.
- `<platform>` — `linux`, `windows`, `macos`, `android`, `ios`, `harmonyos`,
  `web`, `kubernetes`, or `container` in the update feed.
- `<arch>` — `x86_64`, `aarch64` (Linux/Windows), `amd64`/`arm64` for Docker
  image archives (the OCI spelling), or `universal` for multi-architecture
  bundles (macOS, Android, iOS, PWA, Helm).
- `<variant>` — optional: `debug`, `unsigned`, `pwa`, `helm`, `manifests`,
  `docker`.
- `<extension>` — `.tar.gz`, `.zip`, `.deb`, `.rpm`, `.apk`, `.aab`,
  `.xcarchive.zip`, `.tgz`, `.spdx.json`.

Every bundle carries its version (`ai-crt --version` prints `ai-crt v0.2.1`)
and architecture inside the archive name and inside the binaries. The same
convention is consumed by `latest.json` (`tools/release-manifest.mjs`).

## Client packages (version 0.2.1)

| Platform | Architecture | Archive name | Contains |
| --- | --- | --- | --- |
| Linux | x86_64 | `ai-crt-v0.2.1-linux-x86_64.tar.gz` | `ai-crt`, `ironrdp-agent`, `web/`, `systemd/`, `desktop/`, `icons/`, `README.md`, `LICENSE` |
| Linux | x86_64 | `ai-crt-v0.2.1-linux-x86_64.deb` | same files installed to `/usr/local/bin`, `/usr/share/ai-crt/web`, `/lib/systemd/system/ai-crt.service`, `/etc/ai-crt/ai-crt.env`, desktop entry + icons |
| Linux | x86_64 | `ai-crt-v0.2.1-linux-x86_64.rpm` | same layout for RHEL/openEuler/Rocky/bclinux |
| Linux | aarch64 | `ai-crt-v0.2.1-linux-aarch64.tar.gz` | glibc 2.31 (Debian 11) bundle for ARM64 servers, includes `ironrdp-agent` |
| Linux | aarch64 | `ai-crt-v0.2.1-linux-aarch64.deb` | Debian/Ubuntu arm64 package |
| Linux | aarch64 | `ai-crt-v0.2.1-linux-aarch64.rpm` | RPM aarch64 package |
| Windows | x86_64 | `ai-crt-v0.2.1-windows-x86_64.zip` | `ai-crt.exe`, `ironrdp-agent.exe`, `web/`, `ai-crt-desktop.cmd`, `ai-crt-serve.cmd`, `README.md`, `LICENSE` |
| Windows | aarch64 | `ai-crt-v0.2.1-windows-aarch64.zip` | Windows on ARM bundle (same contents) |
| Windows | x86_64 | `ai-crt-v0.2.1-windows-x86_64-setup.exe` | NSIS 安装器（每用户安装到 `%LOCALAPPDATA%\Programs\AI CRT`，创建开始菜单/桌面快捷方式、卸载项；支持 `/S` 静默安装、`/D=<dir>` 自定义目录） |
| macOS | universal (x86_64 + arm64) | `ai-crt-v0.2.1-macos-universal.tar.gz` | universal `ai-crt`, universal `ironrdp-agent`, `web/`, `AI CRT.command`, `start-ai-crt.sh` |
| Android | universal (arm64-v8a, armeabi-v7a, x86_64, x86) | `ai-crt-v0.2.1-android-universal.apk` and `.aab` | complete app: bundled web UI (`assets/web/`) + embedded Rust gateway for all four ABIs (`lib/<abi>/libaicrt.so`, ~14 MB APK); in-app ⚙ settings enable/disable the embedded service and set the web port; release-signed when keystore secrets are configured, otherwise `ai-crt-v0.2.1-android-universal-debug.apk` |
| iOS | universal | `ai-crt-v0.2.1-ios-universal-unsigned.xcarchive.zip` | complete web UI bundled in the app (`web/`), in-app ⚙ settings enable/disable the gateway connection and set host/port, bundled offline UI fallback; unsigned Xcode archive (sign with your Apple team) |
| HarmonyOS | universal | `ai-crt-v0.2.1-harmonyos-universal-pwa.tar.gz` | PWA bundle plus `HARMONY.md` for DevEco packaging |
| Web (PWA) | universal | `ai-crt-v0.2.1-web-universal-pwa.tar.gz` | static web client (`index.html`, assets, `manifest.webmanifest`, `sw.js`) |
| Update feed | any | `ai-crt-v0.2.1-sbom.spdx.json` | SPDX software bill of materials |

Package notes:

- Windows desktop: extract the zip and double-click `ai-crt.exe` (no
  arguments) — it starts the desktop client using the saved configuration
  (`ai-crt config show`) and opens the default browser; `ai-crt-desktop.cmd`
  does the same. Set the web port with `ai-crt config set web.port 8787` or
  `ai-crt desktop --port 8787`; disable auto-start with
  `ai-crt config set web.enabled false`.

- `.deb` declares `Depends: ca-certificates, curl`. On Debian/Ubuntu install
  with `sudo apt install ./ai-crt-v0.2.1-linux-x86_64.deb`; on RHEL-family
  systems that only carry `dpkg` as a secondary tool use the `.rpm` or the
  `.tar.gz` bundle instead (the files still install and the service works).
- `.rpm` is unsigned by default (no signing key is configured). Hosts with
  strict GPG checking install it with
  `sudo rpm -ivh --nosignature ai-crt-v0.2.1-linux-x86_64.rpm` or
  `sudo dnf install --nogpgcheck ./ai-crt-v0.2.1-linux-x86_64.rpm`; sign with
  your own key or cosign if your policy requires it.
- The `.tar.gz` bundle needs no package manager:
  `tar -xzf ai-crt-v0.2.1-linux-x86_64.tar.gz && cd ai-crt-v0.2.1-linux-x86_64 && ./ai-crt desktop`.

## Container deployment packages

| Deployment method | Exact package / reference | How to use |
| --- | --- | --- |
| **Docker image** (registry) | `ghcr.io/lucky95270/ai-crt:v0.2.1` (also `:latest`), multi-arch manifest list for `linux/amd64` and `linux/arm64` | `docker run --rm -p 8787:8787 -e AI_CRT_AUTH_TOKEN="$(openssl rand -base64 48)" ghcr.io/lucky95270/ai-crt:v0.2.1` |
| **Docker offline archive** (x86_64) | `ai-crt-v0.2.1-linux-amd64-docker.tar.gz` | `docker load -i ai-crt-v0.2.1-linux-amd64-docker.tar.gz && docker run ... ghcr.io/lucky95270/ai-crt:v0.2.1` |
| **Docker offline archive** (ARM64) | `ai-crt-v0.2.1-linux-arm64-docker.tar.gz` | `docker load -i ai-crt-v0.2.1-linux-arm64-docker.tar.gz` on an ARM64 host |
| **Docker Compose** | `deploy/docker/compose.yaml` from the repository at tag `v0.2.1` plus image `ghcr.io/lucky95270/ai-crt:v0.2.1` | `AI_CRT_IMAGE=ghcr.io/lucky95270/ai-crt:v0.2.1 AI_CRT_AUTH_TOKEN=... docker compose -f deploy/docker/compose.yaml up -d` |
| **Helm chart** | `ai-crt-v0.2.1-kubernetes-universal-helm.tgz` | `helm upgrade --install ai-crt ai-crt-v0.2.1-kubernetes-universal-helm.tgz -n ai-crt --create-namespace --set auth.token="$AI_CRT_AUTH_TOKEN"` |
| **Raw Kubernetes manifests** | `ai-crt-v0.2.1-kubernetes-universal-manifests.tar.gz` (contains `k8s/base`, `k8s/README.md`) | extract, create the `ai-crt-auth` secret, then `kubectl -n ai-crt apply -k k8s/base` |
| **Systemd service** (inside Linux tar/deb/rpm) | unit `ai-crt.service` + `ai-crt.env.example` | installed by `.deb`/`.rpm`; for the tarball copy `systemd/ai-crt.service` to `/etc/systemd/system/` and `systemctl enable --now ai-crt` |

All container images bundle both `ai-crt` and `ironrdp-agent` (so
`ai-crt rdp …` works inside the image) and the built web client in `/app/web`.

## Web deployment mode (headless server for browser clients)

The web deployment mode is **not** a desktop GUI application. `ai-crt serve` is
a headless server that exposes an HTTP/WebSocket port; users on other machines
open a browser and use the client directly against that port:

```bash
# On the server (Linux/macOS/Windows, container, or Kubernetes):
export AI_CRT_AUTH_TOKEN="$(openssl rand -base64 48)"   # required for non-loopback binds
ai-crt serve --bind 0.0.0.0:8787 --web-root /usr/share/ai-crt/web

# On any other machine's browser:
#   http://<server-ip>:8787
```

Terminate TLS (reverse proxy, ingress, or service mesh) in front of the port
before sending credentials over untrusted networks. The static web client alone
is published as `ai-crt-v0.2.1-web-universal-pwa.tar.gz` for hosting behind any
web server that proxies `/api/` and `/metrics` to the gateway.

`ai-crt desktop` (launchers `ai-crt-desktop.cmd`, `AI CRT.command`,
`desktop/start-ai-crt.sh`, desktop entry `ai-crt.desktop`) is the local desktop
variant: it binds the same gateway to a free loopback port, serves the embedded
web UI and opens the system browser.

## Integrity and automatic updates

- `SHA256SUMS` — SHA-256 of every published asset; optionally signed with
  cosign (`SHA256SUMS.sig`, `SHA256SUMS.pem`) when `COSIGN_PRIVATE_KEY` is set.
- `latest.json` — update feed consumed by `ai-crt update check`,
  `ai-crt update download`, `GET /api/v1/update` and the web update banner.
- Verify a download with `sha256sum -c SHA256SUMS --ignore-missing`.
