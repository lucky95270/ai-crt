# iOS client

The iOS client bundles the complete web UI (`AICrt/web`, copied from
`web/dist` at build time) inside the app bundle and connects to an `ai-crt`
gateway whose host and port are configurable in the app.

- **Settings (⚙ button)** — enable or disable the gateway connection, set the
  gateway host/URL and the web port (`1024–65535`, default `8787`). Settings are
  stored in `UserDefaults` (`gateway_enabled`, `gateway_host`, `gateway_port`).
- **Enabled** — the WKWebView loads `https://<host>:<port>` (plain HTTP is
  accepted only for `127.0.0.1`/`localhost`). Navigation is restricted to the
  configured origin; TLS and client-certificate failures are rejected.
- **Disabled or unreachable** — the app falls back to the bundled offline web
  UI (`web/index.html`) and shows a status banner with a hint to open the
  settings.
- SFTP downloads initiated by the web client are written to the app's Documents
  directory and exposed through the iOS Files app.

Generate and build the Xcode project on macOS with Xcode 16 or newer:

```bash
brew install xcodegen
mkdir -p mobile/ios/AICrt/web && cp -R web/dist/. mobile/ios/AICrt/web/
cd mobile/ios
xcodegen generate
xcodebuild -project AICrt.xcodeproj \
  -scheme AICrt \
  -destination 'generic/platform=iOS' \
  CODE_SIGNING_ALLOWED=NO \
  AICRT_GATEWAY_URL=https://crt.example.com \
  build
```

The iOS app is a client shell around a remote or LAN `ai-crt` gateway (for
example the Windows/macOS/Linux desktop app, the container image or a
Kubernetes/Helm deployment) — iOS does not allow apps to execute bundled
native server processes. Production IPA export requires an Apple Developer
team, provisioning profile, App Store review, and signing secrets held only in
a protected release environment.
