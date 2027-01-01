# Release v0.2.0 verification (2027-01-01)

GitHub Actions `release` run
[53119478653](https://github.com/lucky95270/ai-crt/actions/runs/53119478653)
completed successfully for tag `v0.2.0` at commit `86e16b9` and published 20
release assets under the new `ai-crt-v0.2.0-<platform>-<arch>[-<variant>].<ext>`
naming scheme. The `main` CI run `53119460861` for the same commit also passed.

## Published assets

| Asset | Size (bytes) |
| --- | ---: |
| `ai-crt-v0.2.0-android-universal-debug.apk` | 826,464 |
| `ai-crt-v0.2.0-harmonyos-universal-pwa.tar.gz` | 157,448 |
| `ai-crt-v0.2.0-ios-universal-unsigned.xcarchive.zip` | 545,981 |
| `ai-crt-v0.2.0-kubernetes-universal-helm.tgz` | 3,289 |
| `ai-crt-v0.2.0-kubernetes-universal-manifests.tar.gz` | 1,285 |
| `ai-crt-v0.2.0-linux-aarch64.deb` | 10,134,096 |
| `ai-crt-v0.2.0-linux-aarch64.rpm` | 16,899,773 |
| `ai-crt-v0.2.0-linux-aarch64.tar.gz` | 16,993,903 |
| `ai-crt-v0.2.0-linux-amd64-docker.tar.gz` | 50,760,690 |
| `ai-crt-v0.2.0-linux-arm64-docker.tar.gz` | 50,492,145 |
| `ai-crt-v0.2.0-linux-x86_64.deb` | 11,160,904 |
| `ai-crt-v0.2.0-linux-x86_64.rpm` | 16,847,224 |
| `ai-crt-v0.2.0-linux-x86_64.tar.gz` | 16,968,032 |
| `ai-crt-v0.2.0-macos-universal.tar.gz` | 29,590,799 |
| `ai-crt-v0.2.0-sbom.spdx.json` | 695,925 |
| `ai-crt-v0.2.0-web-universal-pwa.tar.gz` | 144,661 |
| `ai-crt-v0.2.0-windows-aarch64.zip` | 14,867,612 |
| `ai-crt-v0.2.0-windows-x86_64.zip` | 15,638,380 |
| `latest.json` | 6,823 |
| `SHA256SUMS` | 1,869 |

Container image tags published to GHCR: `ghcr.io/lucky95270/ai-crt:v0.2.0`
and `:latest` (multi-arch `linux/amd64` + `linux/arm64`, containing both
`ai-crt` and `ironrdp-agent` plus the web UI).

## Checks performed on the published artifacts

- Downloaded `SHA256SUMS`, `ai-crt-v0.2.0-linux-x86_64.tar.gz`,
  `ai-crt-v0.2.0-windows-x86_64.zip`, `ai-crt-v0.2.0-kubernetes-universal-helm.tgz`
  and `latest.json` from the release; `sha256sum -c` passed for all three
  archives.
- `latest.json` lists 18 assets with platform/arch/kind inference, including
  `kubernetes/universal/helm`, `kubernetes/universal/manifests`,
  `container/x86_64/docker-archive` and `container/aarch64/docker-archive`.
- Released Linux x86_64 tarball extracted in WSL (bclinux 21.10, glibc 2.34):
  `./ai-crt --version` → `ai-crt v0.2.0`; `./ai-crt rdp doctor` → ready
  (`ironrdp-agent 0.2.0`); `./ai-crt desktop --no-open` → health
  `{"status":"ok","service":"ai-crt","version":"0.2.0"}` and `<title>AI CRT</title>`;
  maximum glibc symbol version required by both binaries is `GLIBC_2.30`
  (runs on Debian 11+, Ubuntu 20.04+, bclinux 21.10, RHEL 9+).
- Released Windows x86_64 zip extracted to a clean directory: `ai-crt.exe
  --version` → `ai-crt v0.2.0`; `ai-crt.exe rdp doctor` discovers the sibling
  `ironrdp-agent.exe` (ready); `ai-crt.exe desktop --no-open` serves health
  `{"status":"ok","service":"ai-crt","version":"0.2.0"}`.
- Local pipeline artifacts (`dist/local`, same naming): `.deb` installed in
  WSL, systemd unit `ai-crt.service` active with health OK and title `AI CRT`,
  then removed; `.rpm` installed with `rpm -ivh --nosignature` (hosts with
  strict GPG checking require `--nosignature`/`--nogpgcheck` for unsigned
  packages), service active with health OK and `rdp doctor` ready, then
  removed; Docker archive loaded with `docker load`, image reports
  `ai-crt v0.2.0`, `rdp doctor` ready inside the image, and `serve` with token
  auth responds health OK and `<title>AI CRT</title>`.
- WSL fleet verification (all 6 IPv4/IPv6 endpoints) and localhost RDP
  verification were executed with the same v0.2.0 binaries; see
  [`wsl-fleet-2027-01-01.md`](wsl-fleet-2027-01-01.md) and
  [`rdp-localhost-2027-01-01.md`](rdp-localhost-2027-01-01.md).

## Build note

`ironrdp-rdpdr-native 0.10.0` (dependency of `ironrdp-agent 0.2.0`) uses
`nix::fcntl::renameat2`, which is not available on musl targets. The release
workflow therefore builds Linux x86_64 and aarch64 binaries natively inside
`debian:bullseye` containers (glibc 2.31 baseline, Debian archive repositories)
instead of static musl binaries; `objdump -T` shows a maximum requirement of
`GLIBC_2.30`.
