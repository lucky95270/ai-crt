# iOS shell

The iOS client is a native `WKWebView` shell for the HTTPS/WSS `ai-crt`
gateway. It rejects non-HTTPS navigation, cross-origin navigation, and invalid
certificate trust (the WebKit default). The shell is intentionally thin so the
same Rust gateway and browser terminal renderer are used across platforms.
SFTP downloads initiated by the web client are written to the app's Documents
directory and exposed through the iOS Files app.
HTTP authentication and client-certificate challenges are cancelled; use
system-trusted TLS certificates and the gateway token/OIDC flow.

Generate and build the Xcode project on macOS with Xcode 16 or newer:

```bash
brew install xcodegen
cd mobile/ios
xcodegen generate
xcodebuild -project AICrt.xcodeproj \
  -scheme AICrt \
  -destination 'generic/platform=iOS' \
  CODE_SIGNING_ALLOWED=NO \
  AICRT_GATEWAY_URL=https://crt.example.com \
  build
```

Production IPA export requires an Apple Developer team, provisioning profile,
App Store review, and signing secrets held only in a protected release
environment.
