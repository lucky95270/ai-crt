# HarmonyOS deployment

The current installable HarmonyOS path is the AI CRT PWA: open the HTTPS
gateway in the HarmonyOS browser and add it to the home screen. The manifest,
service worker, icons, responsive layout, and WebSocket terminal are already
served by `ai-crt`.

A native HAP shell is planned around ArkUI's `Web` component and the same
HTTPS/WSS gateway. Its build requires the HarmonyOS/OpenHarmony SDK, Hvigor,
and a Huawei signing profile in a protected self-hosted environment. The Rust
targets `aarch64-unknown-linux-ohos` and `x86_64-unknown-linux-ohos` are reserved
for a later native transport/agent module; they are not claimed as compiled
artifacts in v0.1.
