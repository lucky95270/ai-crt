#!/usr/bin/env node

import process from "node:process";

const VERSION = 1;
const HEADER_LEN = 16;
const KIND_CONNECT = 3;
const KIND_ERROR = 12;
const url = process.argv[2] || "ws://127.0.0.1:8787/api/v1/ws/terminal";
const encoder = new TextEncoder();
const decoder = new TextDecoder();
let sequence = 0;

function encodeJson(kind, value) {
  const payload = encoder.encode(JSON.stringify(value));
  const output = new Uint8Array(HEADER_LEN + payload.length);
  const view = new DataView(output.buffer);
  view.setUint8(0, VERSION);
  view.setUint8(1, kind);
  view.setUint16(2, 0, false);
  view.setUint32(4, 0, false);
  view.setUint32(8, ++sequence, false);
  view.setUint32(12, payload.length, false);
  output.set(payload, HEADER_LEN);
  return output.buffer;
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
  return { kind: view.getUint8(1), payload: bytes.slice(HEADER_LEN) };
}

function expectError(name, request, expectedCode) {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(url);
    socket.binaryType = "arraybuffer";
    const timer = setTimeout(() => {
      socket.close();
      reject(new Error(`${name}: timed out waiting for ${expectedCode}`));
    }, 5_000);
    socket.addEventListener("open", () => {
      socket.send(encodeJson(KIND_CONNECT, request));
    });
    socket.addEventListener("message", (event) => {
      try {
        const frame = decodeFrame(event.data);
        if (frame.kind !== KIND_ERROR) {
          throw new Error(`unexpected frame kind ${frame.kind}`);
        }
        const error = JSON.parse(decoder.decode(frame.payload));
        if (error.code !== expectedCode) {
          throw new Error(`expected ${expectedCode}, received ${error.code}`);
        }
        clearTimeout(timer);
        socket.close();
        resolve();
      } catch (error) {
        clearTimeout(timer);
        socket.close();
        reject(error instanceof Error ? error : new Error(String(error)));
      }
    });
    socket.addEventListener("error", () => {
      clearTimeout(timer);
      reject(new Error(`${name}: websocket error`));
    });
  });
}

const baseRequest = {
  protocol: "ssh",
  username: "test",
  password: "not-sent-when-host-key-is-rejected",
  cols: 80,
  rows: 24,
  terminal: "xterm-256color",
};

await expectError(
  "stored-key-mismatch",
  {
    ...baseRequest,
    host: "known-host.invalid",
    port: 2222,
    host_key_policy: "trust_on_first_use",
    expected_fingerprint: "differentfingerprint",
  },
  "host_key_mismatch",
);
await expectError(
  "strict-unknown-host",
  {
    ...baseRequest,
    host: "unknown-host.invalid",
    port: 22,
    host_key_policy: "strict",
  },
  "host_key_not_trusted",
);

console.log("hostkey-smoke: ok (stored-key conflict and unknown strict host rejected before dial)");
