# ai-crt 自动化构建与发布设计

> 状态：实施方案 v1
> 核对日期：2026-12-31
> 适用范围：`lucky95270/ai-crt` 的二进制、桌面/移动安装包、多架构容器镜像、Helm Chart、校验文件、SBOM、签名与构建证明

## 1. 目标与边界

本方案把一次受保护标签（例如 `v1.2.3`）转换为完整、可验证、可回滚的发布物：

1. Rust 服务端、CLI、终端/文件传输核心以及 Web 前端通过同一提交构建。
2. Linux、Windows、macOS、Android、iOS、OpenHarmony/HarmonyOS 按目标矩阵产出原生产物。
3. 容器产出 `linux/amd64`、`linux/arm64`，按需增加 `linux/arm/v7`，并发布 OCI manifest list。
4. Helm Chart 通过 lint、schema、kind 安装/升级/回滚测试，并作为 OCI artifact 发布。
5. 每个发布物都有 SHA-256、CycloneDX/SPDX SBOM、签名或 Sigstore bundle、构建来源证明。
6. 发布流程只使用受保护标签、受保护环境和最小权限令牌；fork PR 永远拿不到签名密钥。

### 1.1 约束

- 只构建干净室独立实现，不打包原软件的私有二进制、商标、图标、许可证文件或授权绕过组件。
- 工具链、依赖和 GitHub Actions 全部锁定版本；禁止在可复现构建中使用 `latest`。
- 构建任务不持有长期签名私钥。签名由独立的受保护 environment 或云 HSM 完成。
- 没有通过验证的产物不得进入正式 GitHub Release、容器 registry 或 Helm repository。
- `armd64` 按上下文统一解释为 `arm64`；`x64` 与 `x86_64` 是同一种 64 位架构，不重复造架构。`x86` 明确指 32 位 `i686`。

## 2. 当前工具能力与选型

截至 2026-12-31 核对的官方能力：

- GitHub 托管 runner 提供 Linux/Windows ARM64 与 macOS Intel/Apple Silicon 标签，例如 `ubuntu-24.04`、`ubuntu-24.04-arm`、`windows-2025`、`windows-11-arm`、`macos-15-intel`、`macos-15`。
- Rust 官方平台支持页列出 Android 目标以及 OpenHarmony 目标 `aarch64-unknown-linux-ohos`、`armv7-unknown-linux-ohos`、`x86_64-unknown-linux-ohos`。Rust 目标可编译不代表无需 OHOS NDK/sysroot 和链接器。
- GitHub 统一证明动作是 `actions/attest@v4`，可对二进制、容器 digest 和 SBOM 生成签名证明；写证明需要 `id-token: write`、`attestations: write`，推送到 registry 时还需 `packages: write`，关联制品时可用 `artifact-metadata: write`。
- GitHub artifact attestations 在 GitHub Free/Pro/Team 的公开仓库可用；私有或内部仓库需要 GitHub Enterprise Cloud。非 Enterprise 私有仓库必须启用 Cosign/Sigstore bundle 作为替代证明。
- Docker 官方支持通过 Buildx/QEMU 做多平台构建；本项目优先在各架构原生 runner 上构建再合并 manifest，以减少 QEMU 构建时间、超时和交叉编译偏差。

### 2.1 推荐工具链

| 类别 | 推荐实现 | 说明 |
|---|---|---|
| Rust | `rust-toolchain.toml` + `Cargo.lock` + `--locked --frozen` | 所有目标使用同一 Rust 版本 |
| 测试 | `cargo nextest`、标准 `cargo test`、Playwright、Android instrumentation、XCTest | 原生 runner 上跑核心测试 |
| 依赖治理 | `cargo-audit`、`cargo-deny`、`cargo-vet`（可选） | 漏洞、许可证、来源审查 |
| SBOM | `cargo-cyclonedx`、`cyclonedx-npm`/`pnpm` 插件、Syft/BuildKit | 每个发布物单独生成 |
| Android | Android SDK/NDK + Gradle + `cargo-ndk` | NDK/AGP/Gradle 组合固定并季度升级 |
| Linux 交叉 | 原生 ARM64 runner；必要时 `cargo-zigbuild` 或 `cross` | 纯 Rust 优先，减少 C/OpenSSL 交叉依赖 |
| 容器 | Buildx + `docker/build-push-action` + `docker buildx imagetools` | 分架构构建后合并 manifest list |
| Helm | `helm`、`kubeconform`、`helm-unittest`、`chart-testing` + kind | 多版本模板检查和真实安装测试 |
| 证明 | `actions/attest@v4`、`cosign`、`gh attestation verify` | 构建来源、SBOM、镜像签名 |

所有第三方 Action 在生产工作流中必须固定到完整 commit SHA；示例中的 `@v4` 仅用于表达能力，实施时由 Dependabot 升级并审计 SHA。

## 3. 目标与产物矩阵

### 3.1 服务端/桌面二进制

| 阶段 | 平台 | 架构 | Rust target | Runner | 主要产物 | 发布级别 |
|---|---|---|---|---|---|---|
| P0 | Linux | x86_64 | `x86_64-unknown-linux-musl` | `ubuntu-24.04` | 静态 tar.gz、deb/rpm 可选 | GA，默认便携包 |
| P0 | Linux | x86_64 | `x86_64-unknown-linux-gnu` | `ubuntu-24.04` + glibc 2.28 构建容器 | tar.gz、deb/rpm | GA，兼容旧发行版 |
| P0 | Linux | aarch64 | `aarch64-unknown-linux-musl` | `ubuntu-24.04-arm` | 静态 tar.gz | GA |
| P0 | Linux | aarch64 | `aarch64-unknown-linux-gnu` | `ubuntu-24.04-arm` + glibc 2.28 构建容器 | tar.gz、deb/rpm | GA |
| P0 | Windows | x86_64 | `x86_64-pc-windows-msvc` | `windows-2025` | zip、MSI/MSIX | GA，Authenticode 签名 |
| P0 | macOS | x86_64 + aarch64 | `x86_64-apple-darwin` + `aarch64-apple-darwin` | `macos-15-intel` + `macos-15` | universal DMG/PKG、zip | GA，Developer ID 签名并 notarize |
| P1 | Windows | aarch64 | `aarch64-pc-windows-msvc` | `windows-11-arm` | zip、MSI/MSIX | 稳定后 GA |
| P1 | Linux | armv7 | `armv7-unknown-linux-musleabihf` | `ubuntu-24.04` + `cross`/QEMU | tar.gz | 边缘设备，beta |
| P2 | Linux | x86 | `i686-unknown-linux-musl` | `ubuntu-24.04` + 交叉工具链 | tar.gz | legacy/lab |
| P2 | Windows | x86 | `i686-pc-windows-msvc` | `windows-2025` | zip | legacy/lab |
| P2 | OpenHarmony PC | aarch64 | `aarch64-unknown-linux-ohos` | self-hosted `harmonyos-arm64` | 原生模块/HAP | 需 Huawei/OHOS SDK 后 GA |
| P2 | OpenHarmony PC | x86_64 | `x86_64-unknown-linux-ohos` | self-hosted `harmonyos-x64` | 原生模块/HAP | 实验性，不作首发承诺 |

说明：

- `linux_x86_64_gnu` 必须通过 `manylinux_2_28` 或等价方式限制最低 glibc，并在发布门禁中用 `readelf`/`objdump` 检查符号版本，不能直接使用较新 Ubuntu 的系统 glibc 产出后宣称兼容旧发行版。
- Linux 默认下载包推荐 musl 静态版本；GNU 版本用于包管理器和依赖系统库的集成场景。
- macOS 通用包分别编译 `x86_64` 和 `aarch64`，通过 `lipo` 合并 Mach-O，再签名和 notarize；不要依赖未验证的跨 SDK 交叉构建。
- Windows ARM64 由 `windows-11-arm` 原生构建；若 WiX/安装器工具链在 ARM runner 不兼容，则 ARM64 runner 只负责编译，x64 runner 负责签名和打包。

### 3.2 移动端

| 平台 | 用户架构名 | Rust target | 发布级别 | 说明 |
|---|---|---|---|---|
| Android | `arm64-v8a` | `aarch64-linux-android` | GA，AAB/APK 必选 | 现代真机主目标；满足 64 位要求 |
| Android | `armeabi-v7a` | `armv7-linux-androideabi` | 兼容 APK | 老设备侧载；不得单独作为商店发布 |
| Android | `x86_64` | `x86_64-linux-android` | GA/模拟器 | 64 位模拟器与兼容设备；可进入 AAB |
| Android | `x86` | `i686-linux-android` | legacy debug | 32 位旧模拟器；默认不进入商店 AAB |
| iOS | `arm64` | `aarch64-apple-ios` | GA | 真机，必须由 Xcode 签名和导出 IPA |
| iOS Simulator | `arm64` | `aarch64-apple-ios-sim` | CI 测试 | Apple Silicon macOS runner |
| iOS Simulator | `x86_64` | `x86_64-apple-ios` | CI 测试 | Intel macOS runner |
| HarmonyOS/OpenHarmony | `arm64` | `aarch64-unknown-linux-ohos` | 首发主目标 | 需要 OHOS NDK 与 Huawei 签名材料 |
| HarmonyOS/OpenHarmony | `armv7` | `armv7-unknown-linux-ohos` | 可选 | 老设备，按 SDK 支持情况启用 |
| HarmonyOS/OpenHarmony | `x86_64` | `x86_64-unknown-linux-ohos` | 实验性 | Rust 有目标，但商业 HarmonyOS 设备覆盖有限 |
| HarmonyOS/OpenHarmony | `x86` | 无对应官方 Rust 目标 | 不支持 | 不应伪装成可构建目标 |

Android 最低 API 建议先固定为 API 26（Android 8.0），最终值由终端/WebView 和安全库的最低需求决定。发布 AAB 必须包含 `arm64-v8a`；`x86`、`armeabi-v7a` 的存在不替代 64 位包。商店版本必须使用上传密钥或 Play App Signing；CI 不得把 keystore 上传到 artifact。

### 3.3 容器与 Helm

| 类型 | 目标 | 构建方式 | 产物 |
|---|---|---|---|
| OCI 镜像 | `linux/amd64` | `ubuntu-24.04` 原生 Buildx | 单架构 digest |
| OCI 镜像 | `linux/arm64` | `ubuntu-24.04-arm` 原生 Buildx | 单架构 digest |
| OCI 镜像 | `linux/arm/v7`（P1） | Buildx/QEMU 或自托管 ARM runner | 单架构 digest |
| OCI manifest | 上述架构合并 | `docker buildx imagetools create` | 多架构 tag + digest |
| Helm Chart | 架构无关 | `helm package` + OCI push | `ai-crt-<version>.tgz` + OCI artifact |

容器目标映射必须统一：Docker `amd64` = Rust/CPU `x86_64`；Docker `arm64` = `aarch64`；Docker `arm/v7` = 32 位 ARMv7；Docker `386` = 32 位 x86。

## 4. 产物契约与命名

统一命名格式（版本号一律带 `v` 前缀，与 Release tag、`ai-crt --version` 输出一致）：

```text
ai-crt-v<version>-<platform>-<arch>[-<variant>].<ext>
```

示例（完整清单见 `docs/deployment-packages.md`）：

```text
ai-crt-v0.2.0-linux-x86_64.tar.gz / .deb / .rpm
ai-crt-v0.2.0-linux-aarch64.tar.gz / .deb / .rpm
ai-crt-v0.2.0-windows-x86_64.zip
ai-crt-v0.2.0-windows-aarch64.zip
ai-crt-v0.2.0-macos-universal.tar.gz
ai-crt-v0.2.0-android-universal.apk / .aab
ai-crt-v0.2.0-android-universal-debug.apk
ai-crt-v0.2.0-ios-universal-unsigned.xcarchive.zip
ai-crt-v0.2.0-harmonyos-universal-pwa.tar.gz
ai-crt-v0.2.0-web-universal-pwa.tar.gz
ai-crt-v0.2.0-linux-amd64-docker.tar.gz
ai-crt-v0.2.0-linux-arm64-docker.tar.gz
ai-crt-v0.2.0-kubernetes-universal-helm.tgz
ai-crt-v0.2.0-kubernetes-universal-manifests.tar.gz
ai-crt-v0.2.0-sbom.spdx.json
```

每次正式发布必须同时生成：

1. 全部目标二进制和安装包。
2. `SHA256SUMS`。
3. `SHA256SUMS.sigstore.json` 或等价签名文件。
4. 每个二进制的 `*.cdx.json`，容器每个 digest 的 SPDX/CycloneDX SBOM。
5. `release-manifest.json`：版本、提交 SHA、Rust/Node/NDK/Xcode/HarmonyOS 工具链版本、文件列表、SHA-256、镜像 digest、Chart digest、SBOM 路径和证明 ID。
6. 源码归档与第三方许可证清单。
7. GitHub Release、OCI registry 与 Helm OCI 中的引用必须指向同一提交和 digest，不能使用可变标签替代校验。

`release-manifest.json` 必须由最终聚合任务生成，并作为 Release asset 固定保存。禁止发布后原地覆盖 asset。

## 5. 工作流拓扑

建议使用可复用工作流，避免把几百行矩阵塞进单一文件：

```text
ci.yml
  ├─ rust-quality.yml       fmt / clippy / nextest / audit / deny
  ├─ web-quality.yml        typecheck / unit / Playwright
  └─ build-smoke.yml        Linux x64 与 ARM64 代表性构建

build-target.yml (workflow_call)
  └─ 原生/交叉目标矩阵

mobile-release.yml (workflow_call)
  ├─ Android APK/AAB
  ├─ iOS XCFramework/IPA
  └─ HarmonyOS native/HAP

docker-release.yml
  ├─ amd64 digest
  ├─ arm64 digest
  └─ manifest merge + attest + sign

helm-release.yml
  ├─ lint/schema/unit
  ├─ kind install-upgrade-rollback
  └─ OCI push + attest + sign

release.yml
  ├─ 调 build-target / mobile-release
  ├─ 聚合 artifact 与 SBOM
  ├─ 生成 checksums / manifest
  ├─ 受保护 environment 签名
  ├─ 调 docker-release / helm-release
  ├─ GitHub Release（draft -> approved publish）
  └─ verify-release 后置校验
```

### 5.1 触发策略

| 触发 | 行为 |
|---|---|
| PR | 快速质量门禁 + 路径相关的 Linux x64/ARM64 冒烟构建；不读取签名密钥 |
| push `main` | 完整单元/集成测试、Linux x64/ARM64、Docker 未推送构建、Helm kind 测试 |
| 定时 nightly | 全目标编译、移动端模拟器、交叉架构 smoke、依赖/runner 变化哨兵 |
| 受保护 tag `v*` | 全矩阵构建、签名、证明、发布 draft；经 environment 审批后正式发布 |
| `workflow_dispatch` | 指定 version/channel/dry-run；`dry_run=true` 时只产出可下载 artifact，不发布 |

所有工作流使用 `concurrency` 取消同一分支的旧构建；正式 tag 构建不可被普通 PR 构建取消。发布只接受保护规则允许的 tag，并校验 `GITHUB_SHA` 与 tag commit 一致。

## 6. 各平台构建细节

### 6.1 公共前置

- 固定 `rust-toolchain.toml`、`Cargo.lock`、`packageManager`、`pnpm-lock.yaml`、`gradle-wrapper.properties`、NDK、Xcode、OHOS SDK 版本。
- 统一设置 `SOURCE_DATE_EPOCH=$(git show -s --format=%ct HEAD)`；归档文件归一化时间戳、属主和排序。
- 所有 Cargo 命令使用 `--locked --frozen`，Node 使用冻结 lockfile 安装。
- 产物先写入 `dist/<target>/`，禁止工作流之间依赖 runner 临时目录。
- 每个矩阵 job 输出 `target`、`artifact-name`、`sha256` 和 `sbom-name`，供 release assembly 使用。

### 6.2 Linux

```text
cargo build --locked --frozen --release --target x86_64-unknown-linux-musl
cargo nextest run --locked --profile ci
cargo cyclonedx --format json --all
```

- x86_64/ARM64 GNU 包在 glibc 2.28 兼容构建容器中完成，并用脚本检查动态符号版本。
- musl 包使用 `ldd`/`file` 验证静态或受控动态依赖，并在 QEMU 或原生 ARM64 runner 跑 `--version`、健康检查和最小终端连接 smoke。
- ARMv7 只做明确的 beta 通道；若 QEMU 超时，先保证编译、符号和启动 smoke，不把它伪装成完整设备测试。

### 6.3 Windows

- 在 `windows-2025` 和 `windows-11-arm` 原生构建；MSVC 工具链与 Windows SDK 版本固定。
- `cargo test` 在 Windows x64/ARM64 上运行；32 位 x86 为 legacy/lab。
- MSI/MSIX 由固定版本 WiX 或等价工具生成；打包后验证安装、启动、卸载和快捷方式。
- 发布环境使用 Azure Trusted Signing、EV HSM 或企业代码签名服务执行 Authenticode 签名；私钥不进入 GitHub Secrets 明文。
- 签名后用 `Get-AuthenticodeSignature` 和 `signtool verify /pa /all` 检查，时间戳必须可验证。

### 6.4 macOS

- `macos-15-intel` 构建 `x86_64-apple-darwin`，`macos-15` 构建 `aarch64-apple-darwin`。
- 两边分别运行核心测试和最小终端 smoke；随后在 `macos-15` 聚合 universal binary。
- 使用 `lipo -create` 合并 Mach-O，创建 `.app`，再生成 `.dmg`/`.pkg`。
- 对嵌套二进制逐一签名，不能只依赖 `codesign --deep`；签名后 `codesign --verify --strict --verbose=4`。
- `xcrun notarytool submit --wait` 成功后将票据 staple 到发布物；校验 `spctl --assess`。
- Apple 证书、notary API key、issuer 只在受保护 `release-apple` environment 注入。

### 6.5 Android

- 在 `ubuntu-24.04` 安装并固定 Android SDK/NDK、Gradle wrapper、Java 版本和 `cargo-ndk`。
- 每个 ABI 独立编译原生库，再由 Gradle 汇总：

```text
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -t x86 -o app/src/main/jniLibs build --release
./gradlew :app:bundleRelease :app:assembleRelease
```

- AAB 只包含 `arm64-v8a` 和 `x86_64`（以及按产品策略启用的 `armeabi-v7a`，但不得仅发布 32 位）；`x86` 仅生成 debug/legacy APK。
- 使用 `apksigner verify --verbose`、`bundletool validate`、`aapt2 dump badging` 检查签名、ABI 和版本号。
- `versionCode` 使用单调递增 CI 计数或受控发布变量，禁止从时间戳随意生成导致回退。
- 在 Linux 托管 runner 上用硬件加速 Android Emulator 跑 x86_64 instrumentation；ARM64 真机/模拟器测试使用 self-hosted device farm。
- keystore 仅存在于受保护 environment；release job 完成后立即清理临时 keystore，且从不把 keystore 加入 artifact。

### 6.6 iOS

- 先在 `macos-15` 与 `macos-15-intel` 编译 device/simulator 目标，生成 XCFramework 并跑 XCTest。
- `xcodebuild archive` + `xcodebuild -exportArchive` 生成签名 IPA；`ExportOptions.plist` 模板固定，签名身份和 provisioning profile 来自受保护 environment。
- PR 只产出未签名 simulator `.app` 与单元测试结果；正式 IPA 只允许 release tag 构建。
- 发布前用 `codesign --verify`、`security cms -D` 检查嵌入 profile，并在 TestFlight 或指定设备矩阵 smoke。

### 6.7 OpenHarmony/HarmonyOS

- 使用 self-hosted runner 标签 `[self-hosted, linux, harmonyos]` 或 `[self-hosted, windows, harmonyos]`，预装并固定 DevEco/hvigor、OHOS SDK/NDK、Huawei 签名工具链。
- Rust 侧编译：

```text
cargo build --locked --release --target aarch64-unknown-linux-ohos
cargo build --locked --release --target armv7-unknown-linux-ohos
cargo build --locked --release --target x86_64-unknown-linux-ohos
```

- 通过 OHOS NDK 提供 `CC`、`AR`、linker、sysroot；封装成 HAR/原生模块并由 hvigor 生成 HAP。
- aarch64 为 P1 主目标；armv7 按 SDK 支持启用；x86_64 标为实验；32 位 x86 无官方 Rust OHOS 目标，明确不发布。
- 商业 HarmonyOS 签名证书/profile 由 Huawei 开发者账号提供，不能由 CI 自动生成；缺失时只构建 unsigned/diagnostic HAP，并在 manifest 中标注未签名。

### 6.8 Docker 多架构镜像

不要在一个 job 中默认用 QEMU 同时构建所有架构。推荐流程：

1. `ubuntu-24.04` 构建并推送 `linux/amd64` digest。
2. `ubuntu-24.04-arm` 构建并推送 `linux/arm64` digest。
3. 聚合 job 用 `docker buildx imagetools create` 生成 manifest list。
4. 对 manifest digest 生成 SBOM、GitHub attestation，并用 Cosign keyless 签名。
5. 用 `docker buildx imagetools inspect` 验证两个平台 digest 与最终 tag 一致。

容器要求：

- 多阶段构建，最终镜像使用非 root 用户、只读根文件系统兼容、最小基础镜像，并按 digest 固定基础镜像。
- Web 静态资源嵌入 Rust 二进制或作为只读层；不在运行时执行 `npm install`。
- BuildKit 启用 `sbom=true`、`provenance=mode=max`；额外用 Trivy/Grype 扫描 HIGH/CRITICAL 并设为门禁。
- 不把密钥、源码仓库凭据或测试数据复制进镜像；使用 `.dockerignore` 和构建秘密挂载。

### 6.9 Helm 与 Kubernetes

发布前依次执行：

```text
helm lint charts/ai-crt
helm template ai-crt charts/ai-crt --values charts/ai-crt/values.yaml > rendered.yaml
kubeconform -strict -summary rendered.yaml
helm unittest charts/ai-crt
ct lint --charts charts/ai-crt
```

在 kind 中固定测试以下场景：

1. 全新 `helm install`，等待 Deployment/StatefulSet、Service、Ingress、ServiceMonitor 就绪。
2. Web 登录、WebSocket 终端握手、SFTP 文件上传/下载 smoke。
3. `helm upgrade` 保留会话/配置数据；`helm rollback` 回到上一版本。
4. `helm uninstall` 不误删 PVC；显式清理测试 namespace。

Kubernetes 版本策略：至少覆盖最老支持 minor、N-1、发布时最新稳定 minor；kind 镜像版本固定在工作流中。多架构 chart 在 amd64/arm64 kind 节点各跑一次最小 smoke。Helm Chart 通过 `helm package` 后推到 `oci://ghcr.io/lucky95270/charts`，并对 OCI digest 生成 attestation 和 Cosign 签名。

## 7. 质量门禁

### 7.1 PR 门禁

- `cargo fmt --check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo nextest`。
- Web `typecheck`、单元测试、Playwright Chromium/Firefox/WebKit（可用时）核心流程。
- `cargo audit`、`cargo deny check`、lockfile 一致性与禁止未锁定依赖。
- 至少 Linux x86_64 与 Linux ARM64 交叉/原生编译；Windows/macOS 可按路径过滤，但发布前必须全跑。
- SBOM 生成脚本、归档归一化脚本和签名校验脚本的单元测试。

### 7.2 发布门禁

任一条件失败则整次发布失败：

1. 所有声明目标均构建成功；不允许“某个目标默默跳过”。
2. 每个产物有 SHA-256、SBOM、签名/证明；没有孤立 artifact。
3. Linux 兼容性、Windows/macOS 签名、Android APK/AAB、iOS profile、OHOS 签名按平台检查通过。
4. Docker manifest 同时包含 amd64 与 arm64 digest，镜像签名和 attestation 可验证。
5. Helm lint/schema/unit/kind 安装-升级-回滚全部通过。
6. Trivy/Grype 无未豁免的 HIGH/CRITICAL；豁免需带 CVE、理由、到期日。
7. `release-manifest.json` 的 commit、版本、digest 与 GitHub Release 资产逐项一致。
8. 发布后 `verify-release.yml` 重新下载资产并验证校验和、签名、SBOM 与证明；失败时撤回 release 并保留审计记录。

## 8. SBOM、校验、签名与构建证明

### 8.1 生成顺序

```text
build
  -> 归一化/打包
  -> 生成每产物 SBOM
  -> 计算 SHA256SUMS
  -> 生成签名与 GitHub attestation
  -> 组装 release-manifest.json
  -> 受保护环境审批发布
  -> 发布后重新下载校验
```

校验和必须在签名前固定；签名对象是 `SHA256SUMS` 和/或每个 artifact。SBOM 与 provenance 通过 `actions/attest@v4` 绑定到 artifact/digest，不能只作为可被替换的普通文件上传。

### 8.2 GitHub 证明示例

```yaml
permissions:
  contents: read
  id-token: write
  attestations: write
  packages: write
  artifact-metadata: write

steps:
  - uses: actions/attest@v4
    with:
      subject-path: dist/*

  - uses: actions/attest@v4
    with:
      subject-path: dist/ai-crt_1.2.3_linux_x86_64_musl.tar.gz
      sbom-path: dist/ai-crt_1.2.3_linux_x86_64_musl.cdx.json

  - uses: actions/attest@v4
    with:
      subject-name: ghcr.io/lucky95270/ai-crt-server
      subject-digest: sha256:<final-manifest-digest>
      sbom-path: dist/ai-crt-server.spdx.json
      push-to-registry: true
```

验证命令示例：

```text
gh attestation verify dist/ai-crt_1.2.3_linux_x86_64_musl.tar.gz -R lucky95270/ai-crt
gh attestation verify oci://ghcr.io/lucky95270/ai-crt-server@sha256:<digest> -R lucky95270/ai-crt
```

若仓库为 GitHub Free/Pro/Team 私有仓库且没有 Enterprise Cloud，改用 Cosign keyless/OIDC 生成 Sigstore bundle，并将 bundle 与校验和一起发布；不能静默省略来源证明。

### 8.3 签名密钥清单

| 目标 | 凭据/服务 | 存放位置 |
|---|---|---|
| Windows | Azure Trusted Signing/EV HSM 身份 | GitHub OIDC + Azure federation；不存 PFX 明文 |
| macOS/iOS | Developer ID/Apple Development 证书、notary API key、provisioning profile | protected `release-apple` environment |
| Android | upload keystore 与密码 | protected `release-android` environment |
| HarmonyOS | Huawei signing cert/profile | protected `release-harmonyos` self-hosted environment |
| OCI/Helm | Cosign keyless + GitHub OIDC | 无长期私钥；若使用 KMS，走 OIDC/KMS 权限 |
| 通用校验和 | Cosign/minisign | 优先 keyless；长期公钥只用于验证 |

签名任务必须与 PR/构建任务隔离；使用最小权限 environment、required reviewers、防止 tag 改写和 artifact 污染。

## 9. 可复现构建与缓存

- 固定编译器、链接器、SDK、NDK、Xcode、Gradle wrapper、Node、pnpm 和 Action SHA；每周由 dependency sentinel 检查更新，不能自动推送未验证版本。
- 设置 `SOURCE_DATE_EPOCH`，归一化 tar/zip 时间戳、属主、排序和权限；Rust 使用 `--remap-path-prefix` 去除 runner 路径。
- 先比较两次干净构建的未签名产物哈希；签名、notarization、APK 签名会改变字节，不能把这些变化误判为源码不可复现。
- Cargo 缓存按 Rust 版本、target 和 `Cargo.lock` hash 隔离；Gradle/Xcode/BuildKit 缓存同样带 lockfile key。
- 禁止缓存签名目录、keystore、provisioning profile、`~/.docker/config.json` 和未脱敏环境变量。
- artifact retention：PR/nightly 7 天；release candidate 30 天；正式 release 资产和证明永久保留（按仓库保留策略）。

## 10. 分阶段落地

### Phase 0：安全骨架与 Linux 基线

- 建立 `ci.yml`、`build-target.yml`、`release.yml` 和 `scripts/release/`。
- 完成 Linux x86_64/ARM64 的 musl + GNU 构建、测试、SBOM、SHA256SUMS 与未签名 dry-run。
- 固定所有 Action SHA、最小权限、并发和 artifact 契约。
- 验收：tag dry-run 能一次产出两架构二进制、SBOM 和 manifest，且 `verify-release` 能离线/在线复核。

### Phase 1：桌面/服务端与云原生 GA

- 增加 Windows x64、macOS universal、`.deb/.rpm/.msi/.dmg`、多架构 OCI、Helm kind 测试。
- 接入 Windows/macOS 签名与 notarization、Cosign、`actions/attest@v4`。
- 验收：在干净 Windows/macOS/Linux 与 kind 集群完成安装、终端 WebSocket、SFTP smoke、升级/回滚。

### Phase 2：移动端 Beta

- Android：arm64-v8a 与 x86_64 AAB/APK，armeabi-v7a 兼容 APK，x86 legacy debug APK。
- iOS：simulator 测试、受保护 environment 导出 IPA、TestFlight smoke。
- HarmonyOS：接入自托管 OHOS 工具链，先 aarch64 HAP，再评估 armv7。
- 验收：各平台安装包签名可验证，移动设备/模拟器能完成终端输入输出和文件传输。

### Phase 3：覆盖扩展与发布硬化

- Windows ARM64、Linux armv7、x86 legacy、OHOS x86_64 实验包。
- 每周 runner/toolchain sentinel、证书到期告警、SBOM/VEX 管理、可复现性双构建比较。
- 商店自动上传与分阶段 rollout/rollback（先人工审批，再逐步自动化）。

## 11. 风险与取舍

| 风险 | 影响 | 缓解 |
|---|---|---|
| GitHub attestation 私有仓库限制 | 私有仓库无法使用 GitHub Attestations | 使用 Cosign/Sigstore bundle；或升级 Enterprise Cloud |
| Android 32 位/旧 ABI | 现代设备与商店不保证支持 | 64 位 AAB 必选；x86/ARMv7 仅兼容或 legacy 通道 |
| OHOS SDK/Huawei 签名不可用 | 无法在标准托管 runner 生成商业 HAP | 自托管 runner；无签名时只出 diagnostic，不冒充正式包 |
| Apple/Windows 签名材料缺失 | 无法生成可安装的正式包 | 受保护 environment + 明确失败；不能跳过门禁发布 |
| QEMU 构建/测试慢且易抖 | ARMv7 等目标超时 | 优先原生 runner；交叉目标只做必要 smoke，固定超时和重试策略 |
| Windows ARM64 工具链不完整 | 安装器或签名工具不兼容 | 原生编译 + x64 打包/签名双 job 分离 |
| glibc 兼容性误判 | 新系统构建包在旧发行版无法启动 | manylinux 2.28 构建 + 符号版本检查 + 容器矩阵 |
| 标签/资产被替换 | 供应链完整性受损 | 受保护 tag、最小权限、artifact attestation、发布后重新下载校验 |
| 依赖许可与漏洞 | 商用发布风险 | cargo-deny/audit、SBOM、VEX 豁免期限和人工评审 |

## 12. 完成验收清单

- [ ] 一次 tag 运行自动生成所有 P0/P1 目标，无手工上传步骤。
- [ ] Linux x64/ARM64 静态与 GNU 包均在旧发行版容器启动通过。
- [ ] Windows x64/ARM64、macOS universal、Android、iOS、OHOS 产物符合各自签名/安装规则。
- [ ] OCI manifest list 同时包含 amd64/arm64，最终 digest 有 SBOM、签名和证明。
- [ ] Helm Chart lint、schema、unit、kind 安装/升级/回滚通过，并发布到 OCI。
- [ ] 每个 artifact 均有 SHA-256、SBOM、证明/签名和 `release-manifest.json` 记录。
- [ ] `gh attestation verify`、Cosign verify、Windows/macOS/Android/iOS/OHOS 签名验证通过。
- [ ] 发布后重新下载资产验证通过；失败可回滚并保留审计记录。
- [ ] 私有仓库、自托管 HarmonyOS、Apple/Huawei 签名缺失时的行为与提示有自动化测试。
- [ ] 发布说明明确支持架构、实验/legacy 目标、最低 OS 版本和已知限制。

## 13. 官方依据

- GitHub-hosted runners reference: <https://docs.github.com/en/actions/reference/runners/github-hosted-runners>
- GitHub artifact attestations: <https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations>
- Docker multi-platform image with GitHub Actions: <https://docs.docker.com/build/ci/github-actions/multi-platform/>
- Rust Platform Support: <https://doc.rust-lang.org/nightly/rustc/platform-support.html>
