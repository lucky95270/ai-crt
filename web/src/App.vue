<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import {
  Activity,
  ArrowUp,
  CircleCheck,
  Download,
  File,
  Folder,
  FolderOpen,
  KeyRound,
  Link2,
  Menu,
  PanelRight,
  Plus,
  RefreshCw,
  Server,
  Settings2,
  ShieldCheck,
  SquareTerminal,
  Unplug,
  Upload,
  Wifi,
  WifiOff,
  X,
} from "@lucide/vue";
import {
  decodeFrame,
  decodeJson,
  encodeFrame,
  encodeJsonFrame,
  encodeResize,
  encodeText,
  FrameKind,
  type ConnectRequest,
  type ConnectResult,
  type DecodedFrame,
  type ErrorMessage,
  type FileEntry,
  type FileResponse,
  type SessionStateMessage,
} from "./protocol";

type ConnectionStatus = "idle" | "connecting" | "connected" | "closed" | "error";

const terminalHost = ref<HTMLDivElement | null>(null);
const connectDialog = ref<HTMLDialogElement | null>(null);
const mobileSessionsOpen = ref(false);
const mobileInspectorOpen = ref(false);
const status = ref<ConnectionStatus>("connecting");
const statusMessage = ref("Opening demo session");
const activeHost = ref("demo");
const activePort = ref(22);
const activeUser = ref("demo");
const hostFingerprint = ref<string | null>(null);
const demoSession = ref(true);
const terminalSize = ref({ cols: 120, rows: 36 });
const toast = ref<string | null>(null);
const lastSequence = ref(0);
const sftpAvailable = ref(false);
const filePath = ref(".");
const fileEntries = ref<FileEntry[]>([]);
const selectedFile = ref<FileEntry | null>(null);
const filesLoading = ref(false);
const fileError = ref<string | null>(null);
const transferLabel = ref<string | null>(null);
const fileInput = ref<HTMLInputElement | null>(null);

const form = ref({
  host: "",
  port: 22,
  username: "root",
  password: "",
  token: "",
  terminal: "xterm-256color",
  policy: "strict" as "strict" | "trust_on_first_use",
  fingerprint: "",
});

let terminal: Terminal | null = null;
let fitAddon: FitAddon | null = null;
let socket: WebSocket | null = null;
let resizeObserver: ResizeObserver | null = null;
let heartbeatTimer: number | null = null;
let toastTimer: number | null = null;
let sequence = 1;
let fileRequestSequence = 1000;

interface PendingDownload {
  path: string;
  size: number;
  chunks: Uint8Array[];
  received: number;
}

const pendingDownloads = new Map<number, PendingDownload>();
const pendingUploads = new Map<number, Uint8Array>();
const MAX_FILE_TRANSFER_LEN = 64 * 1024 * 1024;
const FILE_CHUNK_SIZE = 64 * 1024;

const statusLabel = computed(() => {
  switch (status.value) {
    case "connected":
      return "Connected";
    case "connecting":
      return "Connecting";
    case "error":
      return "Error";
    case "closed":
      return "Disconnected";
    default:
      return "Idle";
  }
});

const statusClass = computed(() => `status-${status.value}`);
const endpointLabel = computed(() =>
  demoSession.value ? "ai-crt://demo" : `${activeUser.value}@${activeHost.value}:${activePort.value}`,
);
const sizeLabel = computed(() => `${terminalSize.value.cols} x ${terminalSize.value.rows}`);

function socketUrl(): string {
  const scheme = window.location.protocol === "https:" ? "wss:" : "ws:";
  return `${scheme}//${window.location.host}/api/v1/ws/terminal`;
}

function nextSeq(): number {
  sequence = sequence >= 0xffff_ffff ? 1 : sequence + 1;
  return sequence;
}

function sendFrame(kind: FrameKind, payload?: Uint8Array, streamId = 0) {
  if (!socket || socket.readyState !== WebSocket.OPEN) {
    return false;
  }
  socket.send(encodeFrame(kind, payload, nextSeq(), streamId));
  return true;
}

function sendJsonFrame(kind: FrameKind, value: unknown) {
  if (!socket || socket.readyState !== WebSocket.OPEN) {
    return false;
  }
  socket.send(encodeJsonFrame(kind, value, nextSeq()));
  return true;
}

function showToast(message: string) {
  toast.value = message;
  if (toastTimer !== null) {
    window.clearTimeout(toastTimer);
  }
  toastTimer = window.setTimeout(() => {
    toast.value = null;
  }, 6000);
}

function nextFileRequestId(): number {
  fileRequestSequence =
    fileRequestSequence >= 0xffff_ffff ? 1000 : fileRequestSequence + 1;
  return fileRequestSequence;
}

function sendFileCommand(command: Record<string, unknown> & { request_id: number }) {
  return sendJsonFrame(FrameKind.FileCommand, command);
}

function resetFileBrowser(keepPath = false) {
  if (!keepPath) {
    filePath.value = ".";
  }
  fileEntries.value = [];
  selectedFile.value = null;
  filesLoading.value = false;
  fileError.value = null;
  transferLabel.value = null;
  pendingDownloads.clear();
  pendingUploads.clear();
}

function loadFiles(path = filePath.value) {
  if (!sftpAvailable.value || status.value !== "connected") {
    return;
  }
  const requestId = nextFileRequestId();
  filesLoading.value = true;
  fileError.value = null;
  selectedFile.value = null;
  if (
    !sendFileCommand({
      action: "list",
      request_id: requestId,
      path: path || ".",
    })
  ) {
    filesLoading.value = false;
    fileError.value = "session transport is closed";
  }
}

function parentPath(path: string): string {
  const trimmed = path.replace(/\/+$/, "");
  if (!trimmed || trimmed === "." || trimmed === "/") {
    return path.startsWith("/") ? "/" : ".";
  }
  const separator = trimmed.lastIndexOf("/");
  if (separator < 0) {
    return ".";
  }
  if (separator === 0) {
    return "/";
  }
  return trimmed.slice(0, separator);
}

function loadParentDirectory() {
  loadFiles(parentPath(filePath.value));
}

function openFileEntry(entry: FileEntry) {
  if (entry.kind === "directory") {
    loadFiles(entry.path);
  } else {
    selectedFile.value = entry;
  }
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  if (bytes < 1024 * 1024) {
    return `${(bytes / 1024).toFixed(1)} KiB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

function downloadSelected() {
  const entry = selectedFile.value;
  if (!entry || entry.kind !== "file" || !sftpAvailable.value) {
    return;
  }
  if (entry.size > MAX_FILE_TRANSFER_LEN) {
    showToast("Direct browser transfers are limited to 64 MiB");
    return;
  }
  const requestId = nextFileRequestId();
  transferLabel.value = `Downloading ${entry.name}`;
  if (
    !sendFileCommand({
      action: "download",
      request_id: requestId,
      path: entry.path,
    })
  ) {
    transferLabel.value = null;
    showToast("Session transport is closed");
  }
}

function chooseUpload() {
  if (!sftpAvailable.value) {
    return;
  }
  fileInput.value?.click();
}

async function beginUpload(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) {
    return;
  }
  if (file.size > MAX_FILE_TRANSFER_LEN) {
    showToast("Direct browser transfers are limited to 64 MiB");
    return;
  }
  const bytes = new Uint8Array(await file.arrayBuffer());
  const requestId = nextFileRequestId();
  const directory = filePath.value === "." ? "" : filePath.value.replace(/\/+$/, "");
  const targetPath = `${directory}/${file.name}`.replace(/^\/\//, "/");
  pendingUploads.set(requestId, bytes);
  transferLabel.value = `Uploading ${file.name}`;
  if (
    !sendFileCommand({
      action: "upload_start",
      request_id: requestId,
      path: targetPath,
      size: bytes.length,
      overwrite: false,
    })
  ) {
    pendingUploads.delete(requestId);
    transferLabel.value = null;
    showToast("Session transport is closed");
  }
}

async function sendUploadChunks(requestId: number) {
  const bytes = pendingUploads.get(requestId);
  if (!bytes) {
    return;
  }
  let offset = 0;
  while (offset < bytes.length) {
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      pendingUploads.delete(requestId);
      transferLabel.value = null;
      fileError.value = "session transport closed during upload";
      return;
    }
    while (socket.bufferedAmount > 1024 * 1024) {
      await new Promise((resolve) => window.setTimeout(resolve, 10));
    }
    const chunk = bytes.slice(offset, offset + FILE_CHUNK_SIZE);
    if (!sendFrame(FrameKind.FileProgress, chunk, requestId)) {
      pendingUploads.delete(requestId);
      transferLabel.value = null;
      return;
    }
    offset += chunk.length;
    transferLabel.value = `Uploading ${Math.min(100, Math.round((offset / bytes.length) * 100))}%`;
    await new Promise((resolve) => window.setTimeout(resolve, 0));
  }
  pendingUploads.delete(requestId);
  sendFileCommand({ action: "upload_finish", request_id: requestId });
}

function completeDownload(requestId: number) {
  const transfer = pendingDownloads.get(requestId);
  if (!transfer) {
    return;
  }
  pendingDownloads.delete(requestId);
  const blob = new Blob(transfer.chunks as BlobPart[], {
    type: "application/octet-stream",
  });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = transfer.path.split("/").filter(Boolean).pop() || "download.bin";
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  transferLabel.value = null;
}

function handleFileResponse(response: FileResponse) {
  if (!response.ok) {
    pendingDownloads.delete(response.request_id);
    pendingUploads.delete(response.request_id);
    filesLoading.value = false;
    transferLabel.value = null;
    fileError.value = response.error || "file operation failed";
    showToast(fileError.value);
    return;
  }
  switch (response.action) {
    case "list":
      fileEntries.value = response.entries || [];
      if (response.path) {
        filePath.value = response.path;
      }
      filesLoading.value = false;
      fileError.value = null;
      selectedFile.value = null;
      break;
    case "download_start":
      pendingDownloads.set(response.request_id, {
        path: response.path || "",
        size: response.size || 0,
        chunks: [],
        received: 0,
      });
      break;
    case "download_complete":
      completeDownload(response.request_id);
      break;
    case "upload_ready":
      void sendUploadChunks(response.request_id);
      break;
    case "upload_complete":
      transferLabel.value = null;
      loadFiles(filePath.value);
      break;
    case "cancel":
      pendingUploads.delete(response.request_id);
      pendingDownloads.delete(response.request_id);
      transferLabel.value = null;
      break;
    case "mkdir":
    case "remove":
    case "rename":
      loadFiles(filePath.value);
      break;
    default:
      break;
  }
}

function currentSize(): { cols: number; rows: number } {
  if (terminal) {
    return {
      cols: Math.max(2, terminal.cols || 120),
      rows: Math.max(1, terminal.rows || 36),
    };
  }
  return { cols: 120, rows: 36 };
}

function resetTerminal() {
  if (!terminal) {
    return;
  }
  terminal.reset();
  terminal.options.theme = terminalTheme;
  terminal.focus();
}

const terminalTheme = {
  background: "#0a1013",
  foreground: "#d9e5e2",
  cursor: "#19d3b4",
  cursorAccent: "#0a1013",
  selectionBackground: "#245b57",
  black: "#0b1114",
  red: "#f16f6f",
  green: "#61d095",
  yellow: "#e5c15a",
  blue: "#71a7ff",
  magenta: "#c595f2",
  cyan: "#5ed4d1",
  white: "#d9e5e2",
  brightBlack: "#637579",
  brightRed: "#ff8b8b",
  brightGreen: "#7ce3aa",
  brightYellow: "#f4d676",
  brightBlue: "#8cb8ff",
  brightMagenta: "#d7adff",
  brightCyan: "#7ee6e3",
  brightWhite: "#f4fbf9",
};

async function openConnection(request: ConnectRequest) {
  closeSocket();
  sftpAvailable.value = false;
  resetFileBrowser();
  status.value = "connecting";
  statusMessage.value = request.host === "demo" ? "Opening demo session" : `Connecting to ${request.host}`;
  demoSession.value = request.host === "demo";
  activeHost.value = request.host;
  activePort.value = request.port;
  activeUser.value = request.username;
  hostFingerprint.value = request.expected_fingerprint || null;
  resetTerminal();
  await nextTick();
  fitAddon?.fit();

  const socketInstance = new WebSocket(socketUrl());
  socketInstance.binaryType = "arraybuffer";
  socket = socketInstance;

  socketInstance.onopen = () => {
    if (socket !== socketInstance) {
      return;
    }
    const size = currentSize();
    terminalSize.value = size;
    sendJsonFrame(FrameKind.Connect, { ...request, ...size });
  };

  socketInstance.onmessage = (event: MessageEvent<ArrayBuffer>) => {
    if (socket !== socketInstance || !(event.data instanceof ArrayBuffer)) {
      return;
    }
    try {
      handleFrame(decodeFrame(event.data));
    } catch (error) {
      console.error("protocol frame error", error);
      showToast(error instanceof Error ? error.message : "Invalid protocol frame");
    }
  };

  socketInstance.onerror = () => {
    if (socket !== socketInstance) {
      return;
    }
    status.value = "error";
    statusMessage.value = "WebSocket transport error";
    showToast("Unable to reach the ai-crt gateway");
  };

  socketInstance.onclose = () => {
    if (socket !== socketInstance) {
      return;
    }
    if (status.value === "connected" || status.value === "connecting") {
      status.value = "closed";
      statusMessage.value = "Transport closed";
    }
    sftpAvailable.value = false;
    resetFileBrowser();
    socket = null;
  };
}

function handleFrame(frame: DecodedFrame) {
  lastSequence.value = frame.seq;
  switch (frame.kind) {
    case FrameKind.ConnectResult: {
      const result = decodeJson<ConnectResult>(frame.payload);
      if (!result.ok) {
        status.value = "error";
        statusMessage.value = result.message;
        showToast(result.message);
        return;
      }
      status.value = "connected";
      statusMessage.value = result.demo ? "Demo shell" : "SSH2 encrypted session";
      hostFingerprint.value = result.host_fingerprint || null;
      sftpAvailable.value = Boolean(result.sftp_available);
      if (result.demo) {
        activeUser.value = "demo";
        activeHost.value = "demo";
        activePort.value = 0;
      } else if (sftpAvailable.value) {
        resetFileBrowser();
        loadFiles(".");
      }
      connectDialog.value?.close();
      terminal?.focus();
      break;
    }
    case FrameKind.PtyOutput:
      terminal?.write(frame.payload);
      break;
    case FrameKind.Ping:
      sendFrame(FrameKind.Pong, frame.payload);
      break;
    case FrameKind.Pong:
      break;
    case FrameKind.Error: {
      const message = decodeJson<ErrorMessage>(frame.payload);
      status.value = status.value === "connecting" ? "error" : status.value;
      statusMessage.value = message.message;
      showToast(`${message.code}: ${message.message}`);
      terminal?.writeln(`\r\n\x1b[31m[${message.code}] ${message.message}\x1b[0m`);
      break;
    }
    case FrameKind.SessionState: {
      const state = decodeJson<SessionStateMessage>(frame.payload);
      if (state.state === "exited" || state.state === "closed") {
        status.value = "closed";
        statusMessage.value =
          state.exit_code === undefined ? state.state : `${state.state} (${state.exit_code})`;
        sftpAvailable.value = false;
        resetFileBrowser();
        terminal?.writeln(`\r\n\x1b[90m[session ${statusMessage.value}]\x1b[0m`);
      }
      break;
    }
    case FrameKind.FileCommand: {
      const response = decodeJson<FileResponse>(frame.payload);
      handleFileResponse(response);
      break;
    }
    case FrameKind.FileProgress: {
      const transfer = pendingDownloads.get(frame.streamId);
      if (transfer) {
        transfer.chunks.push(frame.payload);
        transfer.received += frame.payload.length;
        transferLabel.value = `Downloading ${Math.min(
          100,
          transfer.size === 0 ? 0 : Math.round((transfer.received / transfer.size) * 100),
        )}%`;
      }
      break;
    }
    case FrameKind.Close:
      status.value = "closed";
      statusMessage.value = "Session closed";
      break;
    default:
      break;
  }
}

function closeSocket() {
  if (socket && socket.readyState === WebSocket.OPEN) {
    sendFrame(FrameKind.Close);
  }
  socket?.close();
  socket = null;
}

async function connectDemo() {
  connectDialog.value?.close();
  mobileSessionsOpen.value = false;
  await openConnection({
    host: "demo",
    port: 0,
    username: "demo",
    cols: currentSize().cols,
    rows: currentSize().rows,
    terminal: "xterm-256color",
    host_key_policy: "trust_on_first_use",
  });
}

async function connectFromForm() {
  const host = form.value.host.trim();
  if (!host) {
    showToast("Host is required");
    return;
  }
  if (!Number.isInteger(form.value.port) || form.value.port < 1 || form.value.port > 65535) {
    showToast("Port must be between 1 and 65535");
    return;
  }
  if (form.value.policy === "strict" && !form.value.fingerprint.trim()) {
    showToast("Strict host-key policy requires a SHA-256 fingerprint");
    return;
  }
  if (!form.value.username.trim() || !form.value.password) {
    showToast("Username and password are required");
    return;
  }
  const size = currentSize();
  const request: ConnectRequest = {
    host,
    port: form.value.port,
    username: form.value.username.trim(),
    password: form.value.password,
    cols: size.cols,
    rows: size.rows,
    terminal: form.value.terminal.trim() || "xterm-256color",
    host_key_policy: form.value.policy,
  };
  if (form.value.token) {
    request.auth_token = form.value.token;
  }
  if (form.value.fingerprint.trim()) {
    request.expected_fingerprint = form.value.fingerprint.trim();
  }
  connectDialog.value?.close();
  mobileSessionsOpen.value = false;
  await openConnection(request);
}

function openConnectDialog() {
  connectDialog.value?.showModal();
  mobileSessionsOpen.value = false;
  nextTick(() => {
    document.getElementById("host-input")?.focus();
  });
}

function disconnect() {
  closeSocket();
  sftpAvailable.value = false;
  resetFileBrowser();
  status.value = "closed";
  statusMessage.value = "Disconnected";
}

function reconnect() {
  if (demoSession.value) {
    void connectDemo();
  } else if (activeHost.value) {
    openConnectDialog();
  }
}

function toggleSessions() {
  mobileSessionsOpen.value = !mobileSessionsOpen.value;
  if (mobileSessionsOpen.value) {
    mobileInspectorOpen.value = false;
  }
}

function toggleInspector() {
  mobileInspectorOpen.value = !mobileInspectorOpen.value;
  if (mobileInspectorOpen.value) {
    mobileSessionsOpen.value = false;
  }
}

onMounted(async () => {
  if (!terminalHost.value) {
    return;
  }
  terminal = new Terminal({
    allowProposedApi: false,
    convertEol: false,
    cursorBlink: true,
    cursorStyle: "block",
    fontFamily: '"JetBrains Mono", "Cascadia Code", "SFMono-Regular", Consolas, monospace',
    fontSize: 14,
    lineHeight: 1.2,
    minimumContrastRatio: 4.5,
    scrollback: 10_000,
    theme: terminalTheme,
  });
  fitAddon = new FitAddon();
  terminal.loadAddon(fitAddon);
  terminal.open(terminalHost.value);
  fitAddon.fit();
  terminal.onData((data) => {
    sendFrame(FrameKind.PtyInput, encodeText(data));
  });
  terminal.onResize(({ cols, rows }) => {
    terminalSize.value = { cols, rows };
    sendFrame(FrameKind.PtyResize, encodeResize(cols, rows));
  });
  resizeObserver = new ResizeObserver(() => {
    try {
      fitAddon?.fit();
    } catch {
      // Layout can be transiently zero-sized while a mobile panel animates.
    }
  });
  resizeObserver.observe(terminalHost.value);
  heartbeatTimer = window.setInterval(() => {
    if (status.value === "connected") {
      sendFrame(FrameKind.Ping);
    }
  }, 20_000);
  await connectDemo();
});

onBeforeUnmount(() => {
  closeSocket();
  resizeObserver?.disconnect();
  if (heartbeatTimer !== null) {
    window.clearInterval(heartbeatTimer);
  }
  if (toastTimer !== null) {
    window.clearTimeout(toastTimer);
  }
  terminal?.dispose();
});
</script>

<template>
  <div class="app-shell">
    <header class="topbar">
      <button class="icon-button mobile-only" aria-label="Toggle sessions" @click="toggleSessions">
        <Menu :size="18" />
      </button>
      <div class="brand">
        <div class="brand-mark" aria-hidden="true">
          <SquareTerminal :size="19" />
        </div>
        <span class="brand-name">AI CRT</span>
        <span class="brand-context">remote workbench</span>
      </div>

      <div class="topbar-center">
        <span class="connection-chip" :class="statusClass">
          <span class="status-dot"></span>
          {{ statusLabel }}
        </span>
        <span class="endpoint">{{ endpointLabel }}</span>
      </div>

      <div class="topbar-actions">
        <button class="icon-button" aria-label="New connection" title="New connection" @click="openConnectDialog">
          <Plus :size="18" />
        </button>
        <button
          class="icon-button"
          aria-label="Reconnect"
          title="Reconnect"
          :disabled="status === 'connecting'"
          @click="reconnect"
        >
          <RefreshCw :size="17" />
        </button>
        <button
          class="icon-button danger"
          aria-label="Disconnect"
          title="Disconnect"
          :disabled="status !== 'connected'"
          @click="disconnect"
        >
          <Unplug :size="17" />
        </button>
        <button class="icon-button mobile-only" aria-label="Toggle inspector" @click="toggleInspector">
          <PanelRight :size="18" />
        </button>
      </div>
    </header>

    <div class="workspace">
      <aside class="sessions-panel" :class="{ open: mobileSessionsOpen }">
        <div class="panel-heading">
          <span>Sessions</span>
          <button class="mini-button" aria-label="Add session" title="New connection" @click="openConnectDialog">
            <Plus :size="15" />
          </button>
        </div>

        <nav class="session-list" aria-label="Sessions">
          <button
            class="session-item active"
            type="button"
            @click="connectDemo"
          >
            <span class="session-icon"><SquareTerminal :size="16" /></span>
            <span class="session-copy">
              <span class="session-name">Demo shell</span>
              <span class="session-meta">local · emulator</span>
            </span>
            <span class="live-dot"></span>
          </button>

          <button v-if="demoSession === false" class="session-item active" type="button">
            <span class="session-icon"><Server :size="16" /></span>
            <span class="session-copy">
              <span class="session-name">{{ activeHost }}</span>
              <span class="session-meta">{{ activeUser }}@{{ activePort }}</span>
            </span>
            <span class="live-dot"></span>
          </button>
        </nav>

        <div class="sessions-footer">
          <button class="primary-action" type="button" @click="openConnectDialog">
            <Plus :size="16" />
            New connection
          </button>
          <div class="security-note">
            <ShieldCheck :size="15" />
            <span>Host keys verified by default</span>
          </div>
        </div>
      </aside>

      <main class="terminal-pane">
        <div class="tab-strip">
          <div class="active-tab">
            <span class="tab-status" :class="statusClass"></span>
            <span class="tab-title">{{ activeHost }}</span>
            <button class="tab-close" aria-label="Close tab" title="Disconnect" @click="disconnect">
              <X :size="13" />
            </button>
          </div>
          <button class="tab-add" aria-label="New connection" title="New connection" @click="openConnectDialog">
            <Plus :size="15" />
          </button>
        </div>
        <section class="terminal-surface">
          <div ref="terminalHost" class="terminal-host" aria-label="Interactive terminal"></div>
        </section>
        <footer class="statusbar">
          <span class="statusbar-item">
            <Wifi v-if="status === 'connected'" :size="13" />
            <WifiOff v-else :size="13" />
            {{ statusMessage }}
          </span>
          <span class="statusbar-spacer"></span>
          <span class="statusbar-item">UTF-8</span>
          <span class="statusbar-item">SSH2</span>
          <span class="statusbar-item">{{ sizeLabel }}</span>
        </footer>
      </main>

      <aside class="inspector-panel" :class="{ open: mobileInspectorOpen }">
        <div class="panel-heading">
          <span>Inspector</span>
          <Activity :size="15" />
        </div>
        <section class="inspector-section">
          <h2>Connection</h2>
          <dl class="detail-list">
            <div>
              <dt>Endpoint</dt>
              <dd>{{ activeHost }}</dd>
            </div>
            <div>
              <dt>Port</dt>
              <dd>{{ activePort || "local" }}</dd>
            </div>
            <div>
              <dt>User</dt>
              <dd>{{ activeUser }}</dd>
            </div>
            <div>
              <dt>State</dt>
              <dd><span class="inline-state" :class="statusClass">{{ statusLabel }}</span></dd>
            </div>
          </dl>
        </section>

        <section class="inspector-section">
          <h2>Transport</h2>
          <div class="transport-row">
            <span class="transport-icon"><KeyRound :size="15" /></span>
            <div>
              <strong>{{ demoSession ? "Demo shell" : "SSH2" }}</strong>
              <span>{{ demoSession ? "Protocol validation" : "Password authentication" }}</span>
            </div>
            <CircleCheck :size="16" class="ok-icon" />
          </div>
          <div v-if="hostFingerprint" class="fingerprint">
            <span>SHA-256</span>
            <code>{{ hostFingerprint }}</code>
          </div>
        </section>

        <section class="inspector-section file-section">
          <div class="section-title-row">
            <h2>Files</h2>
            <div class="file-toolbar">
              <button
                class="mini-button"
                aria-label="Refresh files"
                title="Refresh"
                :disabled="!sftpAvailable || filesLoading"
                @click="loadFiles()"
              >
                <RefreshCw :size="14" />
              </button>
              <button
                class="mini-button"
                aria-label="Parent directory"
                title="Parent directory"
                :disabled="!sftpAvailable || filePath === '.' || filePath === '/'"
                @click="loadParentDirectory"
              >
                <ArrowUp :size="14" />
              </button>
              <button
                class="mini-button"
                aria-label="Upload file"
                title="Upload"
                :disabled="!sftpAvailable || Boolean(transferLabel)"
                @click="chooseUpload"
              >
                <Upload :size="14" />
              </button>
              <button
                class="mini-button"
                aria-label="Download selected file"
                title="Download"
                :disabled="!selectedFile || selectedFile.kind !== 'file' || Boolean(transferLabel)"
                @click="downloadSelected"
              >
                <Download :size="14" />
              </button>
            </div>
          </div>
          <div class="file-location">
            <span>{{ filePath }}</span>
            <span v-if="transferLabel" class="transfer-state">{{ transferLabel }}</span>
          </div>

          <div v-if="!sftpAvailable" class="empty-queue">
            <Folder :size="22" />
            <span>No remote filesystem</span>
          </div>
          <div v-else-if="filesLoading" class="empty-queue">
            <RefreshCw :size="20" class="spin" />
            <span>Loading</span>
          </div>
          <div v-else-if="fileError" class="empty-queue file-error">
            <span>{{ fileError }}</span>
          </div>
          <div v-else-if="fileEntries.length === 0" class="empty-queue">
            <FolderOpen :size="22" />
            <span>Empty directory</span>
          </div>
          <div v-else class="file-list" role="list">
            <button
              v-for="entry in fileEntries"
              :key="entry.path"
              type="button"
              role="listitem"
              class="file-row"
              :class="{ selected: selectedFile?.path === entry.path }"
              :title="entry.path"
              @click="openFileEntry(entry)"
            >
              <span class="file-kind" :class="`kind-${entry.kind}`">
                <FolderOpen v-if="entry.kind === 'directory'" :size="15" />
                <Link2 v-else-if="entry.kind === 'symlink'" :size="15" />
                <File v-else :size="15" />
              </span>
              <span class="file-copy">
                <span class="file-name">{{ entry.name }}</span>
                <span class="file-meta">
                  {{ entry.kind === "directory" ? entry.permissions : formatBytes(entry.size) }}
                </span>
              </span>
            </button>
          </div>
          <input ref="fileInput" class="visually-hidden" type="file" @change="beginUpload" />
        </section>

        <div class="inspector-footer">
          <span>protocol v1</span>
          <span>seq {{ lastSequence }}</span>
        </div>
      </aside>
    </div>

    <dialog ref="connectDialog" class="connect-dialog">
      <form method="dialog" class="connect-form" @submit.prevent="connectFromForm">
        <div class="dialog-heading">
          <div>
            <span class="eyebrow">SSH2</span>
            <h2>New connection</h2>
          </div>
          <button type="button" class="icon-button" aria-label="Close" @click="connectDialog?.close()">
            <X :size="18" />
          </button>
        </div>

        <div class="form-grid two">
          <label class="field host-field">
            <span>Host</span>
            <input id="host-input" v-model.trim="form.host" autocomplete="off" placeholder="server.example.com" />
          </label>
          <label class="field port-field">
            <span>Port</span>
            <input v-model.number="form.port" type="number" min="1" max="65535" />
          </label>
        </div>

        <div class="form-grid two">
          <label class="field">
            <span>Username</span>
            <input v-model.trim="form.username" autocomplete="username" />
          </label>
          <label class="field">
            <span>Password</span>
            <input v-model="form.password" type="password" autocomplete="current-password" />
          </label>
        </div>

        <details class="advanced">
          <summary>
            <Settings2 :size="15" />
            Advanced
          </summary>
          <div class="advanced-body">
            <label class="field">
              <span>Terminal</span>
              <input v-model.trim="form.terminal" autocomplete="off" />
            </label>
            <label class="field">
              <span>Host key policy</span>
              <select v-model="form.policy">
                <option value="strict">Strict</option>
                <option value="trust_on_first_use">Trust on first use</option>
              </select>
            </label>
            <label class="field fingerprint-field">
              <span>Expected SHA-256 fingerprint</span>
              <input
                v-model.trim="form.fingerprint"
                autocomplete="off"
                placeholder="SHA256:..."
                :disabled="form.policy === 'trust_on_first_use' && !form.fingerprint"
              />
            </label>
            <label class="field">
              <span>Gateway token</span>
              <input v-model="form.token" type="password" autocomplete="off" placeholder="Required on public deployments" />
            </label>
          </div>
        </details>

        <div class="dialog-actions">
          <button type="button" class="secondary-action" @click="connectDemo">
            <SquareTerminal :size="16" />
            Demo shell
          </button>
          <button type="submit" class="primary-action confirm">
            <Server :size="16" />
            Connect
          </button>
        </div>
      </form>
    </dialog>

    <Transition name="toast">
      <div v-if="toast" class="toast" role="alert">
        <span>{{ toast }}</span>
        <button aria-label="Dismiss" @click="toast = null"><X :size="15" /></button>
      </div>
    </Transition>
  </div>
</template>
