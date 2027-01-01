#!/usr/bin/env node

import net from "node:net";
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
  CLOSE: 16,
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
  return { kind: view.getUint8(1), payload: bytes.slice(HEADER_LEN) };
}

function fail(message) {
  console.error(`telnet-ws-smoke: ${message}`);
  process.exit(1);
}

const mockServer = net.createServer((socket) => {
  let readySent = false;
  socket.on("data", (chunk) => {
    if (!readySent) {
      readySent = true;
      socket.write("telnet-mock ready\r\n");
      return;
    }
    if (chunk.includes(Buffer.from("show\r"))) {
      socket.write("interface0 up\r\n");
    }
  });
});

await new Promise((resolve, reject) => {
  mockServer.once("error", reject);
  mockServer.listen(0, "127.0.0.1", resolve);
});
const address = mockServer.address();
if (!address || typeof address === "string") {
  fail("mock Telnet server did not expose a TCP port");
}

const timeout = setTimeout(() => fail("timed out waiting for Telnet gateway flow"), 10_000);
const ws = new WebSocket(url);
ws.binaryType = "arraybuffer";
let output = "";
let sentShow = false;

ws.addEventListener("open", () => {
  ws.send(
    encodeFrame(
      KIND.CONNECT,
      encoder.encode(
        JSON.stringify({
          auth_token: process.env.AI_CRT_AUTH_TOKEN,
          protocol: "telnet",
          host: "127.0.0.1",
          port: address.port,
          username: "",
          cols: 100,
          rows: 30,
          terminal: "xterm-256color",
          host_key_policy: "trust_on_first_use",
        }),
      ),
    ),
  );
});

ws.addEventListener("message", (event) => {
  try {
    const frame = decodeFrame(event.data);
    if (frame.kind === KIND.CONNECT_RESULT) {
      const result = JSON.parse(decoder.decode(frame.payload));
      if (!result.ok || result.protocol !== "telnet") {
        fail(`unexpected connect result: ${JSON.stringify(result)}`);
      }
      ws.send(encodeFrame(KIND.PONG));
    } else if (frame.kind === KIND.PTY_OUTPUT) {
      output += decoder.decode(frame.payload, { stream: true });
      if (!sentShow && output.includes("telnet-mock ready")) {
        sentShow = true;
        ws.send(encodeFrame(KIND.PTY_INPUT, encoder.encode("show\r")));
      }
      if (sentShow && output.includes("interface0 up")) {
        ws.send(encodeFrame(KIND.CLOSE));
      }
    } else if (frame.kind === KIND.SESSION_STATE) {
      const state = JSON.parse(decoder.decode(frame.payload));
      if (state.state === "closed" && output.includes("interface0 up")) {
        clearTimeout(timeout);
        ws.close();
        mockServer.close();
        console.log("telnet-ws-smoke: ok (connect, output, input, clean close)");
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

