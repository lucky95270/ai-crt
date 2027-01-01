#!/usr/bin/env node
// Fleet smoke test: connects the ai-crt gateway to a list of SSH targets over
// the binary WebSocket protocol, verifies the terminal, SFTP transfers and
// known-host pinning for every target.
//
// Usage:
//   node tools/fleet-ws-smoke.mjs <ws-url> <targets.json>
//
// targets.json: [{ "name": "node11-v4", "host": "10.200.0.11", "port": 22,
//                  "username": "root", "privateKeyPath": "C:/.../key",
//                  "expectedHostname": "wsl-node11", "expectedArch": "x86_64" }]

import { readFileSync } from "node:fs";
import process from "node:process";
import { setTimeout as delay } from "node:timers/promises";

const VERSION = 1;
const HEADER_LEN = 16;
const KIND = {
  CONNECT: 3,
  CONNECT_RESULT: 4,
  PTY_INPUT: 5,
  PTY_OUTPUT: 6,
  ERROR: 12,
  FILE_COMMAND: 14,
  FILE_PROGRESS: 15,
  CLOSE: 16,
};
const encoder = new TextEncoder();
const decoder = new TextDecoder();

const wsUrl = process.argv[2] || "ws://127.0.0.1:8787/api/v1/ws/terminal";
const targetsPath = process.argv[3];
if (!targetsPath) {
  throw new Error("usage: fleet-ws-smoke.mjs <ws-url> <targets.json>");
}
const targets = JSON.parse(readFileSync(targetsPath, "utf8"));

let sequence = 0;

function encodeFrame(kind, payload = new Uint8Array(), streamId = 0, seq = ++sequence) {
  const output = new Uint8Array(HEADER_LEN + payload.length);
  const view = new DataView(output.buffer);
  view.setUint8(0, VERSION);
  view.setUint8(1, kind);
  view.setUint16(2, 0, false);
  view.setUint32(4, streamId, false);
  view.setUint32(8, seq, false);
  view.setUint32(12, payload.length, false);
  output.set(payload, HEADER_LEN);
  return output.buffer;
}

function encodeJson(kind, value, streamId = 0) {
  return encodeFrame(kind, encoder.encode(JSON.stringify(value)), streamId);
}

function decodeFrame(input) {
  const bytes = new Uint8Array(input);
  const view = new DataView(input);
  const length = view.getUint32(12, false);
  if (
    input.byteLength < HEADER_LEN ||
    view.getUint8(0) !== VERSION ||
    input.byteLength !== HEADER_LEN + length
  ) {
    throw new Error("invalid protocol frame");
  }
  return {
    kind: view.getUint8(1),
    streamId: view.getUint32(4, false),
    seq: view.getUint32(8, false),
    payload: bytes.slice(HEADER_LEN),
  };
}

function decodeJson(payload) {
  return JSON.parse(decoder.decode(payload));
}

function payloadBytes(seed, length) {
  const bytes = new Uint8Array(length);
  for (let index = 0; index < length; index += 1) {
    bytes[index] = (seed + index * 31) % 251;
  }
  return bytes;
}

function bytesEqual(left, right) {
  if (left.length !== right.length) {
    return false;
  }
  for (let index = 0; index < left.length; index += 1) {
    if (left[index] !== right[index]) {
      return false;
    }
  }
  return true;
}

class FleetSession {
  constructor(socket) {
    this.socket = socket;
    this.buffer = "";
    this.pending = [];
    this.waiters = [];
    this.fileResponses = new Map();
    this.downloads = new Map();
    this.closed = false;
    socket.addEventListener("message", (event) => {
      if (!(event.data instanceof ArrayBuffer)) {
        return;
      }
      const frame = decodeFrame(event.data);
      this.dispatch(frame);
    });
    socket.addEventListener("close", () => {
      this.closed = true;
      for (const waiter of this.waiters.splice(0)) {
        waiter.reject(new Error("websocket closed"));
      }
    });
  }

  dispatch(frame) {
    if (frame.kind === KIND.PTY_OUTPUT) {
      this.buffer += decoder.decode(frame.payload);
      this.flushWaiters();
      return;
    }
    if (frame.kind === KIND.FILE_PROGRESS) {
      const download = this.downloads.get(frame.streamId);
      if (download) {
        download.chunks.push(frame.payload);
        download.received += frame.payload.length;
      }
      return;
    }
    if (frame.kind === KIND.FILE_COMMAND) {
      const response = decodeJson(frame.payload);
      if (response.action === "download_start") {
        // Progress frames follow before the terminal download_complete response.
        return;
      }
      const waiter = this.fileResponses.get(response.request_id);
      if (waiter) {
        this.fileResponses.delete(response.request_id);
        waiter.resolve(response);
      } else {
        this.pending.push(response);
      }
      return;
    }
    const waiter = this.waiters.find((item) => item.kind === frame.kind);
    if (waiter) {
      this.waiters.splice(this.waiters.indexOf(waiter), 1);
      waiter.resolve(frame);
    } else {
      this.pending.push(frame);
    }
  }

  flushWaiters() {
    for (const waiter of [...this.waiters]) {
      if (typeof waiter.match === "function" && waiter.match(this.buffer)) {
        this.waiters.splice(this.waiters.indexOf(waiter), 1);
        waiter.resolve(this.buffer);
      }
    }
  }

  waitFor(kind, timeoutMs = 30_000) {
    const existing = this.pending.findIndex((item) => item.kind === kind);
    if (existing >= 0) {
      return Promise.resolve(this.pending.splice(existing, 1)[0]);
    }
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        reject(new Error(`timed out waiting for frame kind ${kind}`));
      }, timeoutMs);
      this.waiters.push({
        kind,
        resolve: (frame) => {
          clearTimeout(timer);
          resolve(frame);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
    });
  }

  waitForOutput(pattern, timeoutMs = 30_000) {
    if (pattern.test(this.buffer)) {
      return Promise.resolve(this.buffer);
    }
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        reject(new Error(`timed out waiting for terminal output ${pattern}`));
      }, timeoutMs);
      this.waiters.push({
        kind: "output",
        match: (text) => pattern.test(text),
        resolve: (text) => {
          clearTimeout(timer);
          resolve(text);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
    });
  }

  send(frame) {
    this.socket.send(frame);
  }

  async fileCommand(command, timeoutMs = 30_000) {
    const responsePromise = new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.fileResponses.delete(command.request_id);
        reject(new Error(`timed out waiting for file response ${command.action}`));
      }, timeoutMs);
      this.fileResponses.set(command.request_id, {
        resolve: (response) => {
          clearTimeout(timer);
          resolve(response);
        },
      });
    });
    this.send(encodeJson(KIND.FILE_COMMAND, command));
    return responsePromise;
  }

  close() {
    try {
      this.send(encodeFrame(KIND.CLOSE));
    } catch {
      // socket already closed
    }
    this.socket.close();
  }
}

function openSocket() {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(wsUrl);
    socket.binaryType = "arraybuffer";
    const timer = setTimeout(() => {
      socket.close();
      reject(new Error("timed out opening websocket"));
    }, 10_000);
    socket.addEventListener("open", () => {
      clearTimeout(timer);
      resolve(socket);
    });
    socket.addEventListener("error", () => {
      clearTimeout(timer);
      reject(new Error("websocket error"));
    });
  });
}

async function connectTarget(target, privateKey, policy, expectedFingerprint) {
  const socket = await openSocket();
  const session = new FleetSession(socket);
  const request = {
    protocol: "ssh",
    host: target.host,
    port: target.port ?? 22,
    username: target.username ?? "root",
    auth_method: "public_key",
    private_key: privateKey,
    cols: 120,
    rows: 36,
    terminal: "xterm-256color",
    host_key_policy: policy,
    ...(expectedFingerprint ? { expected_fingerprint: expectedFingerprint } : {}),
  };
  session.send(encodeJson(KIND.CONNECT, request));
  const first = await Promise.race([
    session.waitFor(KIND.CONNECT_RESULT, 30_000).then((frame) => ({ kind: "result", frame })),
    session.waitFor(KIND.ERROR, 30_000).then((frame) => ({ kind: "error", frame })),
  ]);
  if (first.kind === "error") {
    const error = decodeJson(first.frame.payload);
    session.close();
    throw new Error(`connect failed: ${error.code}: ${error.message}`);
  }
  const result = decodeJson(first.frame.payload);
  if (!result.ok) {
    session.close();
    throw new Error(`connect rejected: ${result.message}`);
  }
  return { session, result };
}

async function verifyTarget(target, privateKey) {
  const label = target.name;
  const { session, result } = await connectTarget(target, privateKey, "trust_on_first_use");
  if (!result.sftp_available) {
    session.close();
    throw new Error(`${label}: SFTP subsystem is unavailable`);
  }
  if (!result.host_fingerprint?.startsWith("SHA256:")) {
    session.close();
    throw new Error(`${label}: missing host fingerprint`);
  }

  // Terminal: run a command through the PTY and wait for its marker output.
  const marker = `AI_CRT_FLEET_${label}`;
  const command = `echo "${marker}|$(hostname)|$(uname -m)"\n`;
  session.send(encodeFrame(KIND.PTY_INPUT, encoder.encode(command)));
  const escaped = marker.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const pattern = new RegExp(`^${escaped}\\|([^|\\r\\n]+)\\|([^|\\r\\n]+)`, "m");
  const output = await session.waitForOutput(pattern);
  const matched = output.match(pattern);
  if (!matched) {
    session.close();
    throw new Error(`${label}: unexpected terminal output`);
  }
  const [, hostname, arch] = matched;
  if (target.expectedHostname && hostname !== target.expectedHostname) {
    session.close();
    throw new Error(`${label}: hostname ${hostname} != ${target.expectedHostname}`);
  }
  if (target.expectedArch && arch !== target.expectedArch) {
    session.close();
    throw new Error(`${label}: arch ${arch} != ${target.expectedArch}`);
  }

  // SFTP: list, upload, download, verify, rename, remove.
  const list = await session.fileCommand({ action: "list", request_id: 1001, path: "/tmp" });
  if (!list.ok || !Array.isArray(list.entries)) {
    session.close();
    throw new Error(`${label}: SFTP list failed: ${list.error}`);
  }

  const payload = payloadBytes(target.name.length, 20_000);
  const remotePath = `/tmp/ai-crt-fleet-${label}.bin`;
  const renamedPath = `/tmp/ai-crt-fleet-${label}-renamed.bin`;
  const start = await session.fileCommand({
    action: "upload_start",
    request_id: 1002,
    path: remotePath,
    size: payload.length,
    overwrite: true,
  });
  if (!start.ok) {
    session.close();
    throw new Error(`${label}: upload_start failed: ${start.error}`);
  }
  for (let offset = 0; offset < payload.length; offset += 4096) {
    const chunk = payload.subarray(offset, Math.min(offset + 4096, payload.length));
    session.send(encodeFrame(KIND.FILE_PROGRESS, chunk, 1002));
  }
  const finish = await session.fileCommand({ action: "upload_finish", request_id: 1002 });
  if (!finish.ok || finish.size !== payload.length) {
    session.close();
    throw new Error(`${label}: upload_finish failed: ${finish.error}`);
  }

  session.downloads.set(1003, { chunks: [], received: 0 });
  const downloadRequest = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`${label}: download timed out`)), 30_000);
    session.fileResponses.set(1003, {
      resolve: (response) => {
        clearTimeout(timer);
        resolve(response);
      },
    });
  });
  session.send(
    encodeJson(KIND.FILE_COMMAND, { action: "download", request_id: 1003, path: remotePath }),
  );
  const download = await downloadRequest;
  const downloaded = session.downloads.get(1003);
  session.downloads.delete(1003);
  const merged = Buffer.concat(downloaded.chunks.map((chunk) => Buffer.from(chunk)));
  if (!download.ok || downloaded.received !== payload.length || !bytesEqual(merged, payload)) {
    session.close();
    throw new Error(
      `${label}: download mismatch (ok=${download.ok}, received=${downloaded.received}, expected=${payload.length})`,
    );
  }

  const renamed = await session.fileCommand({
    action: "rename",
    request_id: 1004,
    from: remotePath,
    to: renamedPath,
  });
  if (!renamed.ok) {
    session.close();
    throw new Error(`${label}: rename failed: ${renamed.error}`);
  }
  const removed = await session.fileCommand({ action: "remove", request_id: 1005, path: renamedPath });
  if (!removed.ok) {
    session.close();
    throw new Error(`${label}: remove failed: ${removed.error}`);
  }
  const after = await session.fileCommand({ action: "list", request_id: 1006, path: "/tmp" });
  if (after.entries?.some((entry) => entry.name === `ai-crt-fleet-${label}-renamed.bin`)) {
    session.close();
    throw new Error(`${label}: removed file still listed`);
  }

  session.close();
  await delay(100);

  // Second connection: the gateway must reuse the pinned host key (strict).
  const pinned = await connectTarget(target, privateKey, "strict", result.host_fingerprint);
  if (pinned.result.host_fingerprint !== result.host_fingerprint) {
    pinned.session.close();
    throw new Error(`${label}: host fingerprint changed between connections`);
  }
  pinned.session.close();
  await delay(100);

  // A conflicting explicit fingerprint must be rejected before dialing.
  let conflictRejected = false;
  try {
    const conflict = await connectTarget(target, privateKey, "strict", "SHA256:definitely-wrong");
    conflict.session.close();
  } catch (error) {
    conflictRejected = String(error).includes("host_key_mismatch");
  }
  if (!conflictRejected) {
    throw new Error(`${label}: conflicting fingerprint was not rejected`);
  }

  return {
    label,
    hostname,
    arch,
    fingerprint: result.host_fingerprint,
    uploaded: payload.length,
  };
}

const results = [];
for (const target of targets) {
  const privateKey = readFileSync(target.privateKeyPath, "utf8");
  const started = Date.now();
  try {
    const outcome = await verifyTarget(target, privateKey);
    results.push(outcome);
    console.log(
      `fleet-ws-smoke: ok ${outcome.label} host=${outcome.hostname} arch=${outcome.arch} ` +
        `fp=${outcome.fingerprint} bytes=${outcome.uploaded} (${Date.now() - started}ms)`,
    );
  } catch (error) {
    console.error(`fleet-ws-smoke: FAIL ${target.name}: ${error instanceof Error ? error.message : error}`);
    process.exitCode = 1;
  }
}
if (process.exitCode) {
  console.error(`fleet-ws-smoke: ${results.length}/${targets.length} targets passed`);
} else {
  console.log(`fleet-ws-smoke: all ${targets.length} targets passed`);
}
