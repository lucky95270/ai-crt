# Android shell

The Android client is a native WebView shell for the HTTPS/WSS `ai-crt`
gateway. It contains no native libraries and therefore produces an
ABI-independent APK that runs on `arm64-v8a`, `armeabi-v7a`, `x86`, and
`x86_64` Android devices.

Build with JDK 17 and Android SDK 35:

```bash
cd mobile/android
gradle -PaiCrtGatewayUrl=https://crt.example.com assembleRelease
```

Provide `AI_CRT_ANDROID_KEYSTORE`, `AI_CRT_ANDROID_STORE_PASSWORD`,
`AI_CRT_ANDROID_KEY_ALIAS`, and `AI_CRT_ANDROID_KEY_PASSWORD` in the protected
release environment to sign a production APK/AAB. Without those variables,
`assembleDebug` is the expected local package.

For a launcher override during development:

```bash
adb shell am start -n io.aicrt.app/.MainActivity \
  --es gateway https://crt.example.com
```

The shell enforces HTTPS, rejects TLS errors and client-certificate prompts,
disables cleartext traffic, and restricts navigation to the configured origin.
Native Rust protocol bindings and USB serial/OTG support are planned separately;
this shell currently uses the same browser client and WebSocket protocol as the
PWA.
