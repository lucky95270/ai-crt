# Client application verification: Windows double-click, web enable/port settings, complete Android/iOS apps (2027-01-01)

Follow-up round after the first v0.2.0 release: the Windows executable did not
open when double-clicked, the Android/iOS packages were small shells without
the full application, and clients lacked enable/disable + web port settings.

## Windows / desktop clients

- `ai-crt` launched with **no arguments** (the way Windows Explorer launches a
  double-clicked `ai-crt.exe`) now starts desktop mode instead of printing CLI
  help. Verified with the release binary in an extracted bundle layout
  (`ai-crt.exe`, `ironrdp-agent.exe`, `web/`, launchers) started with working
  directory `C:\Windows`:
  - `GET http://127.0.0.1:18804/api/v1/health` → `{"status":"ok","service":"ai-crt","version":"0.2.0"}`
  - `GET /` → `<title>AI CRT</title>`
  - console output: `ai-crt v0.2.0 desktop — serving …\web`, `open this address in a browser: http://127.0.0.1:18804`
- Saved configuration (`ai-crt config show|path|set`, file `config.json` in the
  data directory):
  - default: `web.enabled=true`, `web.port=8787`, `web.bind=127.0.0.1:8787`
  - `ai-crt config set web.port 18802` → no-arg launch served on `127.0.0.1:18802`
  - `ai-crt desktop --port 18801` → explicit port used (strict: busy port is an error)
  - `ai-crt config set web.enabled false` → no-arg launch prints how to re-enable
    and exits 0 without starting the service; `ai-crt desktop` reports the
    disabled state
- Unit tests cover config defaults, round-trip save/load, invalid keys/values,
  partial JSON, CLI parsing for `desktop --port`, `serve --port`,
  `config set`, and strict bind handling.

## Android client (complete application)

The APK now contains the full web UI and the Rust gateway for every ABI:

- Web UI bundled as `assets/web/` (9 entries: `index.html`, hashed JS/CSS,
  icons, `manifest.webmanifest`, `sw.js`) — Gradle task `syncWebAssets` copies
  `web/dist` into generated assets before merging.
- Embedded gateway cross-compiled with Android NDK 29 (`cargo-ndk`, API 26):

  | ABI | ELF binary | Size |
  | --- | --- | ---: |
  | `arm64-v8a` | `aarch64-linux-android` PIE, `/system/bin/linker64` | 6,760,344 bytes |
  | `armeabi-v7a` | `armv7-linux-androideabi` PIE, `/system/bin/linker` | 4,764,684 bytes |
  | `x86_64` | `x86_64-linux-android` PIE | 7,811,472 bytes |
  | `x86` | `i686-linux-android` PIE | 8,153,360 bytes |

- Local `gradle assembleDebug` build succeeded; APK `app-debug.apk`:
  - size **14,488,138 bytes** (previous shell APK: 826,464 bytes)
  - `aapt2 dump badging`: `package: name='io.aicrt.app' versionCode='200' versionName='v0.2.0'`, `native-code: 'arm64-v8a' 'armeabi-v7a' 'x86' 'x86_64'`
  - contains `assets/web/index.html` and `lib/{arm64-v8a,armeabi-v7a,x86,x86_64}/libaicrt.so`
- In-app settings (⚙ overlay button): switch “启用内置 Web 服务” and Web port
  field (1024–65535, default 8787), persisted in `SharedPreferences`
  (`service_enabled`, `web_port`). On launch the app extracts `assets/web` to
  `filesDir/web`, executes `nativeLibraryDir/libaicrt.so serve --bind
  127.0.0.1:<port> --web-root … --profile-store … --known-hosts …`, waits for
  `/api/v1/health`, then loads `http://127.0.0.1:<port>/`. Disabling the switch
  stops the process and keeps the settings screen visible. Navigation is
  restricted to the loopback origin; cleartext is allowed only for the embedded
  gateway.
- Limitation of this environment: no Android device or emulator was attached, so
  the APK was verified statically (build, manifest, contents, ELF inspection)
  rather than launched on a device.

## iOS client (complete application)

- The built web UI is bundled into the app (`AICrt/web` folder reference in
  `project.yml`; copied from `web/dist` by the release workflow before
  `xcodegen generate`).
- In-app settings (⚙ button, `UIAlertController`): enable/disable the gateway
  connection (“关闭网关”), gateway host/URL and web port (1024–65535, default
  8787), persisted in `UserDefaults` (`gateway_enabled`, `gateway_host`,
  `gateway_port`). When disabled or unreachable the app loads the bundled
  offline web UI (`web/index.html`) and shows a status banner; plain HTTP is
  accepted only for `127.0.0.1`/`localhost`.
- The iOS job in the release workflow compiles the updated Swift code and
  bundles the web assets on the macOS runner (see the release verification
  summary).

## Release workflow and local pipeline

- `release.yml`: `android` job now depends on `web`, downloads `web-dist`,
  installs NDK 29 via `android-actions/setup-android`, builds `ai-crt` for the
  four Android targets with `cargo-ndk`, installs the binaries as
  `lib/<abi>/libaicrt.so`, then runs Gradle. The `ios` job downloads `web-dist`
  and copies it into `mobile/ios/AICrt/web` before `xcodegen`.
- `tools/build-local.ps1`: builds the Android gateway with `cargo-ndk` using an
  ASCII `CARGO_TARGET_DIR` (ld.lld on Windows cannot open object paths with CJK
  characters), copies the four binaries into `jniLibs/<abi>/libaicrt.so`, and
  verifies that the APK contains `assets/web/index.html` and all four
  `lib/<abi>/libaicrt.so` entries.

## Published release (run 53129693167, commit a2daa39, tag v0.2.0)

The GitHub Actions `release` workflow completed successfully and republished
all 20 assets of release `v0.2.0`:

| Asset | Size (bytes) | Note |
| --- | ---: | --- |
| `ai-crt-v0.2.0-android-universal-debug.apk` | 14,487,182 | complete Android app: `assets/web/` (9 files) + `lib/<abi>/libaicrt.so` for `arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`; `versionName='v0.2.0'` (`versionCode=200`); was 826,464 bytes |
| `ai-crt-v0.2.0-ios-universal-unsigned.xcarchive.zip` | 725,054 | `AI CRT.app/web/` bundled (11 entries: `index.html`, JS/CSS, icons, manifest, service worker); was 545,981 bytes |
| `ai-crt-v0.2.0-windows-x86_64.zip` | 15,656,701 | double-click `ai-crt.exe` starts desktop mode (verified from the published zip) |
| other 17 assets | — | Linux x86_64/aarch64 tar/deb/rpm, macOS universal, Docker amd64/arm64 archives, Helm, Kubernetes manifests, HarmonyOS/Web PWA, SBOM, `latest.json`, `SHA256SUMS` |

Checks verified on the published files:

- `SHA256SUMS`: `ai-crt-v0.2.0-windows-x86_64.zip` and
  `ai-crt-v0.2.0-android-universal-debug.apk` both `OK`.
- Published Windows zip extracted to a clean directory and started with no
  arguments (as Explorer does on double-click) from working directory
  `C:\Windows` with saved config port `18805`:
  `GET /api/v1/health` → `{"status":"ok","service":"ai-crt","version":"0.2.0"}`,
  `GET /` → `<title>AI CRT</title>`, `ai-crt.exe --version` → `ai-crt v0.2.0`,
  `ai-crt.exe config show` → `web.enabled: true`, `web.port: 8787`,
  `web.bind: 127.0.0.1:8787`.
- Published Android APK inspected with `aapt2 dump badging` and archive
  listing: `package: name='io.aicrt.app' versionCode='200' versionName='v0.2.0'`,
  `native-code: 'arm64-v8a' 'armeabi-v7a' 'x86' 'x86_64'`,
  `assets/web/index.html` + 8 web assets, and all four `lib/<abi>/libaicrt.so`.
- CI iOS artifact inspected: `AI CRT.app/web/index.html` plus its assets are
  present in the unsigned xcarchive; the updated Swift controller compiled on
  the macOS runner.

Runtime note: the Android APK was not launched on a physical device or emulator
in this environment (no device attached); verification covers the Gradle
build/lint, APK manifest, packaged web assets and ELF binaries for all ABIs.
