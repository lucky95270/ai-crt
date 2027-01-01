# Android client

The Android client is a complete, self-contained application:

- **Bundled web UI** — the built web client (`web/dist`) is packaged inside the
  APK as `assets/web/` and extracted to the app's private storage on first run.
- **Embedded Rust gateway** — the `ai-crt` gateway is cross-compiled for every
  Android ABI (`arm64-v8a`, `armeabi-v7a`, `x86_64`, `x86`) and packaged as
  `lib/<abi>/libaicrt.so`. On launch the app executes it as a native process
  bound to `127.0.0.1:<port>`; it provides SSH/SFTP/Telnet/SCP, saved profiles,
  known-host pinning and the WebSocket terminal directly on the device.
- **In-app settings (⚙ button)** — the user can enable or disable the embedded
  web service and choose the loopback port (`1024–65535`, default `8787`). The
  choice is persisted in `SharedPreferences` (`service_enabled`, `web_port`).
  When the service is disabled the settings screen stays visible and the
  gateway is not started. The WebView only loads the loopback origin, rejects
  TLS/client-certificate errors and non-trusted navigation, and allows
  cleartext only for `127.0.0.1`/`localhost`.
- **Downloads** — Blob downloads stream through a bounded JavaScript bridge
  into the app's external Downloads folder; uploads use Android's document
  picker.

## Build

Prerequisites: JDK 17, Android SDK 35, Android NDK (e.g. `ndk;29.0.14206865`),
Rust with `cargo-ndk`, and a built web client (`web/dist`).

```bash
# 1. Build the web client
(cd web && npm ci && npm run build)

# 2. Build the embedded gateway for all Android ABIs
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/29.0.14206865"
cargo install cargo-ndk --locked
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 -t x86 \
  -o mobile/android/app/src/main/jniLibs build --locked --release -p ai-crt
for abi in arm64-v8a armeabi-v7a x86_64 x86; do
  dir="mobile/android/app/src/main/jniLibs/$abi"
  mv "$(find "$dir" -maxdepth 1 -type f | head -1)" "$dir/libaicrt.so"
done

# 3. Build the APK
cd mobile/android
./gradlew -PaiCrtVersionName=v0.2.0 -PaiCrtVersionCode=200 assembleDebug
```

The Gradle build copies `web/dist` into the generated `assets/web` directory
automatically (task `syncWebAssets`) and fails with a clear message if the web
client has not been built.

Provide `AI_CRT_ANDROID_KEYSTORE`, `AI_CRT_ANDROID_STORE_PASSWORD`,
`AI_CRT_ANDROID_KEY_ALIAS`, and `AI_CRT_ANDROID_KEY_PASSWORD` in the protected
release environment to sign a production APK/AAB. Without those variables,
`assembleDebug` is the expected local package. `aiCrtGatewayUrl` is still
accepted for compatibility but is no longer required: the app defaults to the
embedded loopback service.
