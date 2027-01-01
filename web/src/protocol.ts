export const PROTOCOL_VERSION = 1;
export const HEADER_LEN = 16;

export type ConnectionProtocol = "ssh" | "telnet" | "demo";
export type SshAuthMethod = "password" | "public_key";

export enum FrameKind {
  Hello = 1,
  HelloAck = 2,
  Connect = 3,
  ConnectResult = 4,
  PtyInput = 5,
  PtyOutput = 6,
  PtyResize = 7,
  FlowCredit = 8,
  Ack = 9,
  Ping = 10,
  Pong = 11,
  Error = 12,
  SessionState = 13,
  FileCommand = 14,
  FileProgress = 15,
  Close = 16,
}

export interface ConnectRequest {
  auth_token?: string;
  protocol?: ConnectionProtocol;
  host: string;
  port: number;
  username: string;
  password?: string;
  auth_method?: SshAuthMethod;
  private_key?: string;
  passphrase?: string;
  cols: number;
  rows: number;
  terminal: string;
  host_key_policy: "strict" | "trust_on_first_use";
  expected_fingerprint?: string;
}

export interface ConnectResult {
  ok: boolean;
  session_id: string;
  message: string;
  host_fingerprint?: string;
  demo?: boolean;
  sftp_available?: boolean;
  protocol?: ConnectionProtocol;
}

export interface FileEntry {
  name: string;
  path: string;
  kind: "file" | "directory" | "symlink" | "other";
  size: number;
  permissions: string;
  modified_unix?: number;
}

export interface FileResponse {
  request_id: number;
  action: string;
  ok: boolean;
  path?: string;
  size?: number;
  entries?: FileEntry[];
  error?: string;
}

export interface ErrorMessage {
  code: string;
  message: string;
}

export interface SessionStateMessage {
  state: string;
  exit_code?: number;
}

export interface DecodedFrame {
  kind: FrameKind;
  flags: number;
  streamId: number;
  seq: number;
  payload: Uint8Array;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

export function encodeFrame(
  kind: FrameKind,
  payload: Uint8Array = new Uint8Array(),
  seq = 0,
  streamId = 0,
): ArrayBuffer {
  const output = new Uint8Array(HEADER_LEN + payload.length);
  const view = new DataView(output.buffer);
  view.setUint8(0, PROTOCOL_VERSION);
  view.setUint8(1, kind);
  view.setUint16(2, 0, false);
  view.setUint32(4, streamId, false);
  view.setUint32(8, seq, false);
  view.setUint32(12, payload.length, false);
  output.set(payload, HEADER_LEN);
  return output.buffer;
}

export function encodeJsonFrame<T>(
  kind: FrameKind,
  value: T,
  seq = 0,
  streamId = 0,
): ArrayBuffer {
  return encodeFrame(kind, encoder.encode(JSON.stringify(value)), seq, streamId);
}

export function encodeResize(cols: number, rows: number): Uint8Array {
  const output = new Uint8Array(8);
  const view = new DataView(output.buffer);
  view.setUint32(0, cols, false);
  view.setUint32(4, rows, false);
  return output;
}

export function decodeFrame(input: ArrayBuffer): DecodedFrame {
  if (input.byteLength < HEADER_LEN) {
    throw new Error("frame is shorter than the 16-byte header");
  }
  const bytes = new Uint8Array(input);
  const view = new DataView(input);
  if (view.getUint8(0) !== PROTOCOL_VERSION) {
    throw new Error(`unsupported protocol version ${view.getUint8(0)}`);
  }
  const kind = view.getUint8(1) as FrameKind;
  const flags = view.getUint16(2, false);
  const streamId = view.getUint32(4, false);
  const seq = view.getUint32(8, false);
  const length = view.getUint32(12, false);
  if (input.byteLength !== HEADER_LEN + length) {
    throw new Error("frame payload length does not match header");
  }
  return {
    kind,
    flags,
    streamId,
    seq,
    payload: bytes.slice(HEADER_LEN),
  };
}

export function decodeJson<T>(payload: Uint8Array): T {
  return JSON.parse(decoder.decode(payload)) as T;
}

export function encodeText(value: string): Uint8Array {
  return encoder.encode(value);
}
