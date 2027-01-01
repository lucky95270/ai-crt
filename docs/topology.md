# ai-crt 分层构建拓扑与应用架构（以底层功能为核心，Web 为可选访问方式）

原则：**底层应用在最下面**，实现原程序（SecureCRT/SecureFX 9.6.3）的完整功能；**Web 网页版只是访问/使用方式之一**，
通过开关控制是否暴露 Web 端口。开启 Web 后，任何平台的浏览器都可以使用与原应用相同的全部功能（终端、多会话、
SFTP/SCP/FTP 文件传输、端口转发、RDP、会话管理、日志等）；关闭 Web 时，底层应用仍可作为原生桌面/命令行/移动应用独立运行。

## 1. 分层逻辑

```text
Layer 0  核心引擎（core）：Rust `ai-crt`（SSH2/Telnet/SFTP/SCP/FTP/SSH 隧道/ProxyJump/本地 PTY/RDP 引擎/会话存储/已知主机）
         ├─ 原生界面层：Windows/macOS 原生窗口（WebView2/WKWebView）、Android/iOS 内嵌内核、CLI
         └─ 可选 Web 模块：AI_CRT_WEB_ENABLED=true|false + 端口（AI_CRT_PORT / web.port）——开启后浏览器访问完整功能

Layer 1  客户端/部署包（每个包都内置 Web 开关能力：开启或关闭 Web 网页版）
         bin-pages → linux → 各发行版部署包 → 各架构 → Web 开关
         mobile    → Android → 各 ABI 架构 → Web 开关
         mobile    → iOS → 各架构 → Web 开关
         mobile    → HarmonyOS → 各架构 → Web 开关
         desktop/server → 二进制 → 各架构 → Web 开关
         desktop/server → Windows 各版本 → 各架构 → Web 开关
         desktop/server → macOS 各版本 → 各架构 → Web 开关
         desktop/server → HarmonyOS PC 各版本 → 各架构 → Web 开关
         desktop/server → 统信 UOS / 麒麟 Kylin 各版本 → 各架构 → Web 开关
         container → docker / containerd / podman → 各架构 → Web 开关
         container → docker-compose → 各架构 → Web 开关
         container → docker-swarm → 各架构 → Web 开关
         container → k8s → 各架构 → Web 开关
         container → helm → 各架构 → Web 开关
         container → k8s/helm → Windows 图形化安装构建的容器 → 浏览器访问完整功能
```

## 2. 各分支对应的产物命名（版本 `v<ver>`，如 v0.2.1）

| 拓扑分支 | 产物（`ai-crt-v<ver>-...`） | 说明 |
| --- | --- | --- |
| bin-pages → linux → Debian/Ubuntu/UOS/麒麟 | `linux-x86_64.deb`、`linux-aarch64.deb` | dpkg 安装，systemd 单元 `ai-crt.service`，Web 开关：`AI_CRT_WEB_ENABLED` / `ai-crt config set web.enabled` |
| bin-pages → linux → RHEL/openEuler/Rocky/麒麟/openSUSE | `linux-x86_64.rpm`、`linux-aarch64.rpm` | RPM 安装（未签名时 `--nosignature`），同上 Web 开关 |
| bin-pages → linux → 通用/容器基座 | `linux-x86_64.tar.gz`、`linux-aarch64.tar.gz` | 含 `ai-crt`、`ironrdp-agent`、`web/`、`desktop/`、`systemd/`、`icons/`；glibc 2.30 基线 |
| mobile → Android → arm64-v8a / armeabi-v7a / x86_64 / x86 | `android-universal.apk` / `.aab`（或 `-debug.apk`） | 内嵌完整 Web UI + 4 ABI 的 Rust 内核，⚙ 设置开关内置 Web 服务与端口 |
| mobile → iOS → arm64 设备 | `ios-universal-unsigned.xcarchive.zip` | 内嵌 Web UI + `libai_crt_mobile.a`（进程内网关），⚙ 设置开关与端口 |
| mobile → HarmonyOS → ARM64 | `harmonyos-universal-pwa.tar.gz`（完整 Web 应用，可打包 HAP） | PWA 离线界面 + 连接网关，网关端控制 Web 开关 |
| desktop/server → 二进制 → x86_64/aarch64 | 各平台 `tar.gz`/`zip` 中的 `ai-crt`、`ai-crt-gui` | CLI 与原生窗口程序 |
| desktop/server → Windows 各版本 (x64/arm64) | `windows-x86_64.zip`、`windows-aarch64.zip`、`windows-x86_64-setup.exe`（NSIS 安装器） | zip 便携包 + setup.exe 安装器（每用户安装，创建开始菜单/桌面快捷方式与卸载项）；含 `AI CRT.exe`（原生窗口，内置完整功能与 Web 服务开关）、`ai-crt.exe`、`ironrdp-agent.exe`、`web/` |
| desktop/server → macOS 各版本 (x86_64+arm64) | `macos-universal.tar.gz` | `ai-crt`、`ai-crt-gui`、`ironrdp-agent` 通用二进制 |
| desktop/server → 统信/麒麟各版本 | 同 Linux `.deb`/`.rpm`（x86_64/aarch64） | UOS/Kylin 兼容 Debian/RPM 家族 |
| container → docker/containerd/podman → amd64/arm64 | `ghcr.io/lucky95270/ai-crt:v<ver>`、`linux-amd64-docker.tar.gz`、`linux-arm64-docker.tar.gz` | OCI 镜像（同时可用于 containerd/podman `load`） |
| container → docker-compose → amd64/arm64 | `compose-universal.tar.gz`（含 `compose.yaml` + `.env.example`） | `docker compose up -d`，`AI_CRT_WEB_ENABLED` 可选 |
| container → docker-swarm → amd64/arm64 | `swarm-universal.tar.gz`（含 `stack.yaml`） | `docker stack deploy -c stack.yaml ai-crt` |
| container → k8s → amd64/arm64 | `kubernetes-universal-manifests.tar.gz`（`k8s/base`） | `kubectl apply -k`，Deployment 环境变量 `AI_CRT_WEB_ENABLED` |
| container → helm → amd64/arm64 | `kubernetes-universal-helm.tgz` | `helm upgrade --install`，values：`web.enabled`、`service.port` |
| container → k8s/helm → Windows 图形化 | Windows 安装包 `AI CRT.exe` + 容器镜像（Windows 图形化界面通过内嵌 Web 服务以浏览器访问完整功能） | Windows 包内 `AI CRT.exe` 启动本地/指定端口 Web 服务，其它机器浏览器访问；容器化部署使用同一镜像 + `AI_CRT_WEB_ENABLED=true` |
| 共享 Web 资产 | `web-universal-pwa.tar.gz` | 完整 Web 客户端（所有开启 Web 的部署共用） |
| 校验/更新 | `SHA256SUMS`、`latest.json`、`sbom.spdx.json` | 每版本必出 |

## 3. Web 网页版开关（统一语义）

| 部署形态 | 开启 Web（默认/推荐） | 关闭 Web（仅原生/API） |
| --- | --- | --- |
| CLI / 服务器 (`ai-crt serve`) | `--web-enabled true`（默认）或 `AI_CRT_WEB_ENABLED=true`，浏览器访问 `http://<host>:<port>/` | `--web-enabled false` 或 `AI_CRT_WEB_ENABLED=false`：`/` 返回 503 提示，`/api/v1/*`、`/api/v1/ws/terminal` 仍供原生客户端使用 |
| 容器/Compose/Swarm/K8s/Helm | 环境变量 `AI_CRT_WEB_ENABLED=true`（Helm `web.enabled=true`） | 设为 `false`（Helm `web.enabled=false`），API 保留 |
| Windows/macOS/Linux 桌面 | `ai-crt config set web.enabled true` + `web.port <端口>`；`AI CRT.exe`/`ai-crt-gui` 内置 Web 服务于本地窗口/浏览器 | `ai-crt config set web.enabled false`：不启动 Web 服务；`serve --web-enabled false` 关闭静态网页 |
| Android | ⚙ 设置「启用内置 Web 服务」+ 端口 | 关闭开关停止内嵌网关进程 |
| iOS | ⚙ 设置网关开关 + 主机/端口（127.0.0.1 为内置网关） | 「关闭网关」回退内置离线界面 |

所有分支共用同一底层引擎与同一 `web-universal-pwa` 前端，因此开启 Web 后，浏览器可获得与原应用一致的全部功能。

## 4. GitHub Actions 流水线与本地流水线映射

| 层级 | Workflow Job | 产物 artifact |
| --- | --- | --- |
| core | `web`（core → web UI assets） | `web-dist`、`web-pwa` |
| bin-pages → linux | `linux`（x86_64/aarch64，Debian 11 容器构建） | `linux-x86_64`、`linux-aarch64`（tar.gz/deb/rpm） |
| desktop → Windows | `windows`（x86_64 + aarch64，含 `AI CRT.exe`） | `windows-x86_64`、`windows-aarch64` |
| desktop → macOS | `macos`（universal） | `macos-universal` |
| mobile → Android | `android`（4 ABI 内嵌网关） | `android` |
| mobile → iOS | `ios`（内嵌网关静态库） | `ios` |
| mobile → HarmonyOS | `harmony` | `harmony` |
| core | `sbom` | `sbom` |
| container → helm/k8s | `helm` | `helm-chart`（helm + manifests） |
| container → docker/containerd/podman | `container` | `container-archives`（amd64/arm64 docker save） |
| container → compose/swarm | `container-bundles` | `container-bundles` |
| release | `publish-release` | 汇总全部资产、`SHA256SUMS`、`latest.json` |

本地流水线 `tools/build-local.ps1` 遵循同一分层（web → Windows GUI zip → Linux tar/deb/rpm → Helm/manifests → Docker 镜像 → compose/swarm bundle → Android → smoke）。
