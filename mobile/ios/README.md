# iOS client

The iOS client is a self-contained application:

- **Bundled web UI** — `web/dist` is copied into `AICrt/web` (folder reference)
  at build time and shipped inside `AI CRT.app`.
- **Embedded Rust gateway** — `crates/ai-crt-mobile` builds a static library
  (`libai_crt_mobile.a`) for `aarch64-apple-ios` exposing a C ABI
  (`ai_crt_mobile_start`, `ai_crt_mobile_stop`, `ai_crt_mobile_version`,
  `ai_crt_mobile_is_running`). The app links it and runs the full `ai-crt`
  gateway (SSH/SFTP/Telnet/SCP, profiles, known hosts, WebSocket terminal) on
  `127.0.0.1:<port>` inside the app process.
- **Settings (⚙ button)** — enable/disable the gateway, choose the host and the
  web port (`1024–65535`, default `8787`; host `127.0.0.1`/`localhost` runs the
  embedded gateway, any other host connects to a remote `ai-crt` gateway).
  Values are stored in `UserDefaults` (`gateway_enabled`, `gateway_host`,
  `gateway_port`). When disabled the app shows the bundled offline UI.
- Navigation is restricted to the loopback/remote gateway origin (or the
  bundled `web/` directory in offline mode); TLS and client-certificate
  failures are rejected; SFTP downloads go to the app's Documents directory.

Generate and build the Xcode project on macOS with Xcode 16 or newer:

```bash
brew install xcodegen
mkdir -p mobile/ios/AICrt/web && cp -R web/dist/. mobile/ios/AICrt/web/
rustup target add aarch64-apple-ios
CARGO_PROFILE_RELEASE_STRIP=debuginfo cargo build --locked --release -p ai-crt-mobile --target aarch64-apple-ios
mkdir -p mobile/ios/lib && cp target/aarch64-apple-ios/release/libai_crt_mobile.a mobile/ios/lib/
cd mobile/ios
xcodegen generate
xcodebuild -project AICrt.xcodeproj \
  -scheme AICrt \
  -destination 'generic/platform=iOS' \
  CODE_SIGNING_ALLOWED=NO \
  build
```

Production IPA export requires an Apple Developer team, provisioning profile,
App Store review, and signing secrets held only in a protected release
environment.
