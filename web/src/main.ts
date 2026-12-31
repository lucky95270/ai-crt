import { createApp } from "vue";
import "@xterm/xterm/css/xterm.css";
import "./styles.css";
import App from "./App.vue";

createApp(App).mount("#app");

if (import.meta.env.PROD && "serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    void navigator.serviceWorker.register("/sw.js");
  });
}
