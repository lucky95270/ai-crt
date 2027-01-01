#!/usr/bin/env node

import process from "node:process";

const VERSION = 1;
const HEADER_LEN = 16;
const KIND = {
  CONNECT: 3,
  CONNECT_RESULT: 4,
  PTY_INPUT: 5,
  PTY_OUTPUT: 6,
  ERROR: 12,
  SESSION_STATE: 13,
  PONG: 11,
};

const url = process.argv[2] || "ws://127.0.0.1:8787/api/v1/ws/terminal";
const encoder = new TextEncoder();
const decoder = new TextDecoder();
let sequence = 0;

function encodeFrame(kind, payload = new Uint8Array(), seq = ++sequence, streamId = 0) {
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

function encodeJson(kind, value) {
  return encodeFrame(kind, encoder.encode(JSON.stringify(value)));
}

function decodeFrame(input) {
  const bytes = new Uint8Array(input);
  const view = new DataView(input);
  if (input.byteLength < HEADER_LEN || view.getUint8(0) !== VERSION) {
    throw new Error("invalid protocol header");
  }
  const length = view.getUint32(12, false);
  if (input.byteLength !== HEADER_LEN + length) {
    throw new Error("frame length mismatch");
  }
  return {
    kind: view.getUint8(1),
    seq: view.getUint32(8, false),
    payload: bytes.slice(HEADER_LEN),
  };
}

function fail(message) {
  console.error(`ws-smoke: ${message}`);
  process.exit(1);
}

const timeout = setTimeout(() => fail("timed out waiting for demo shell"), 10_000);
const ws = new WebSocket(url);
ws.binaryType = "arraybuffer";
let output = "";
let sentHelp = false;
let sentExit = false;
let connectResultReceived = false;

ws.addEventListener("open", () => {
  const request = {
    auth_token: process.env.AI_CRT_AUTH_TOKEN,
    host: "demo",
    port: 0,
    username: "demo",
    cols: 100,
    rows: 30,
    terminal: "xterm-256color",
    host_key_policy: "trust_on_first_use",
  };
  ws.send(encodeJson(KIND.CONNECT, request));
});

ws.addEventListener("message", (event) => {
  try {
    const frame = decodeFrame(event.data);
    if (frame.kind === KIND.CONNECT_RESULT) {
      const result = JSON.parse(decoder.decode(frame.payload));
      if (!result.ok) {
        fail(`connect rejected: ${result.message}`);
      }
      connectResultReceived = true;
      ws.send(encodeFrame(KIND.PONG));
    } else if (frame.kind === KIND.PTY_OUTPUT) {
      output += decoder.decode(frame.payload, { stream: true });
      if (!sentHelp && output.includes("clean-room remote terminal")) {
        sentHelp = true;
        ws.send(encodeFrame(KIND.PTY_INPUT, encoder.encode("help\r")));
      }
      if (sentHelp && !sentExit && output.includes("Commands:")) {
        sentExit = true;
        ws.send(encodeFrame(KIND.PTY_INPUT, encoder.encode("exit\r")));
      }
    } else if (frame.kind === KIND.SESSION_STATE && sentExit) {
      const state = JSON.parse(decoder.decode(frame.payload));
      if (connectResultReceived && output.includes("Commands:") && state.state === "closed") {
        clearTimeout(timeout);
        ws.close();
        console.log("ws-smoke: ok (connected, help output, clean close)");
        process.exit(0);
      }
    } else if (frame.kind === KIND.ERROR) {
      const error = JSON.parse(decoder.decode(frame.payload));
      fail(`${error.code}: ${error.message}`);
    }
  } catch (error) {
    fail(error instanceof Error ? error.message : String(error));
  }
});

ws.addEventListener("error", () => fail(`websocket error connecting to ${url}`));
