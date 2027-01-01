#!/usr/bin/env node

import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import process from "node:process";
import { setTimeout as delay } from "node:timers/promises";

const gatewayUrl = process.argv[2] || "http://127.0.0.1:8787";
const screenshotPath = process.argv[3] || "";
const candidates = [
  process.env.CHROME_PATH,
  "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
  "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
  "/usr/bin/google-chrome",
  "/usr/bin/google-chrome-stable",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
].filter(Boolean);
const browserPath = candidates.find((candidate) => existsSync(candidate));

if (!browserPath) {
  throw new Error("Chrome or Edge was not found; set CHROME_PATH");
}

function fail(message) {
  throw new Error(`ui-smoke: ${message}`);
}

class CdpClient {
  constructor(url) {
    this.socket = new WebSocket(url);
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Map();
    this.socket.addEventListener("message", (event) => {
      const message = JSON.parse(String(event.data));
      if (message.id) {
        const waiter = this.pending.get(message.id);
        this.pending.delete(message.id);
        if (message.error) {
          waiter?.reject(new Error(message.error.message));
        } else {
          waiter?.resolve(message.result);
        }
        return;
      }
      const listeners = this.listeners.get(message.method) || [];
      for (const listener of listeners) {
        listener(message.params);
      }
    });
    this.opened = new Promise((resolve, reject) => {
      this.socket.addEventListener("open", resolve, { once: true });
      this.socket.addEventListener("error", () => reject(new Error("CDP socket error")), {
        once: true,
      });
    });
  }

  async send(method, params = {}) {
    await this.opened;
    const id = this.nextId++;
    const response = new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
    });
    this.socket.send(JSON.stringify({ id, method, params }));
    return await response;
  }

  on(method, listener) {
    const listeners = this.listeners.get(method) || [];
    listeners.push(listener);
    this.listeners.set(method, listeners);
  }

  async evaluate(expression) {
    const result = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (result.exceptionDetails) {
      fail(result.exceptionDetails.text || "page evaluation failed");
    }
    return result.result.value;
  }
}

const profileDir = await mkdtemp(path.join(os.tmpdir(), "ai-crt-ui-smoke-"));
const browser = spawn(
  browserPath,
  [
    "--headless=new",
    "--disable-gpu",
    "--disable-dev-shm-usage",
    "--no-first-run",
    "--no-default-browser-check",
    "--no-sandbox",
    "--remote-debugging-port=0",
    `--user-data-dir=${profileDir}`,
    "about:blank",
  ],
  { stdio: "ignore", windowsHide: true },
);

let client;
try {
  const portFile = path.join(profileDir, "DevToolsActivePort");
  for (let attempt = 0; attempt < 80 && !existsSync(portFile); attempt += 1) {
    await delay(100);
  }
  if (!existsSync(portFile)) {
    fail("browser did not expose a DevTools port");
  }
  const [port] = (await readFile(portFile, "utf8")).trim().split(/\r?\n/);
  const targetResponse = await fetch(
    `http://127.0.0.1:${port}/json/new?${encodeURIComponent("about:blank")}`,
    { method: "PUT" },
  );
  if (!targetResponse.ok) {
    fail(`could not create browser target: HTTP ${targetResponse.status}`);
  }
  const target = await targetResponse.json();
  client = new CdpClient(target.webSocketDebuggerUrl);
  await client.opened;
  await client.send("Page.enable");
  await client.send("Runtime.enable");
  const loaded = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("page load timed out")), 10_000);
    client.on("Page.loadEventFired", () => {
      clearTimeout(timer);
      resolve();
    });
  });
  await client.send("Page.navigate", { url: gatewayUrl });
  await loaded;
  await delay(1_200);

  const desktop = await client.evaluate(`(() => {
    const bodyText = document.body.innerText;
    return {
      title: document.title,
      connected: document.querySelector(".connection-chip")?.textContent?.includes("Connected") === true,
      terminalReady: Boolean(document.querySelector(".terminal-host .xterm")),
      demoMentioned: bodyText.includes("Demo shell") || bodyText.includes("clean-room remote terminal"),
      saveDisabled: document.querySelector(".save-session-action")?.disabled === true,
      folderAction: Boolean(document.querySelector('[aria-label="Create folder"]')),
      overflow: document.documentElement.scrollWidth - window.innerWidth,
    };
  })()`);
  if (
    desktop.title !== "AI CRT" ||
    !desktop.connected ||
    !desktop.terminalReady ||
    !desktop.demoMentioned ||
    !desktop.saveDisabled ||
    !desktop.folderAction ||
    desktop.overflow > 1
  ) {
    fail(`desktop assertions failed: ${JSON.stringify(desktop)}`);
  }

  await client.send("Emulation.setDeviceMetricsOverride", {
    width: 390,
    height: 844,
    deviceScaleFactor: 1,
    mobile: true,
  });
  await delay(350);
  const mobile = await client.evaluate(`(() => {
    const menu = document.querySelector('[aria-label="Toggle sessions"]').getBoundingClientRect();
    const brand = document.querySelector(".brand").getBoundingClientRect();
    const actions = document.querySelector(".topbar-actions").getBoundingClientRect();
    const center = getComputedStyle(document.querySelector(".topbar-center")).display;
    return {
      menuRight: menu.right,
      brandLeft: brand.left,
      brandRight: brand.right,
      actionsLeft: actions.left,
      actionsRight: actions.right,
      center,
      viewport: window.innerWidth,
      overflow: document.documentElement.scrollWidth - window.innerWidth,
    };
  })()`);
  if (
    mobile.menuRight > mobile.brandLeft + 1 ||
    mobile.brandRight > mobile.actionsLeft + 1 ||
    mobile.actionsRight > mobile.viewport + 1 ||
    mobile.center !== "none" ||
    mobile.overflow > 1
  ) {
    fail(`mobile layout assertions failed: ${JSON.stringify(mobile)}`);
  }

  await client.evaluate(`document.querySelector('[aria-label="Toggle sessions"]').click()`);
  await delay(250);
  const drawer = await client.evaluate(`(() => {
    const panel = document.querySelector(".sessions-panel");
    const rect = panel.getBoundingClientRect();
    return { open: panel.classList.contains("open"), left: rect.left, right: rect.right };
  })()`);
  if (!drawer.open || drawer.left < -1 || drawer.right <= 0) {
    fail(`mobile sessions drawer did not open: ${JSON.stringify(drawer)}`);
  }

  if (screenshotPath) {
    const screenshot = await client.send("Page.captureScreenshot", { format: "png" });
    await writeFile(screenshotPath, Buffer.from(screenshot.data, "base64"));
  }
  console.log("ui-smoke: ok (desktop render, demo session, controls, mobile layout, drawer)");
} finally {
  try {
    await client?.send("Browser.close");
  } catch {
    // The browser may already have closed after a failed assertion.
  }
  await Promise.race([
    new Promise((resolve) => browser.once("exit", resolve)),
    delay(2_000).then(() => browser.kill()),
  ]);
  try {
    // Chrome may still be flushing its profile directory; retry briefly and
    // never let cleanup failures fail the smoke test.
    await rm(profileDir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  } catch {
    // Best-effort cleanup.
  }
}
