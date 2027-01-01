<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import {
  Activity,
  ArrowUp,
  BookmarkPlus,
  CircleCheck,
  Download,
  File,
  Folder,
  FolderOpen,
  FolderPlus,
  KeyRound,
  Link2,
  Menu,
  PanelRight,
  Pencil,
  Plus,
  RefreshCw,
  Server,
  Settings2,
  ShieldCheck,
  SquareTerminal,
  Trash2,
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
  type ConnectionProtocol,
  type DecodedFrame,
  type ErrorMessage,
  type FileEntry,
  type FileResponse,
  type SessionStateMessage,
  type SshAuthMethod,
} from "./protocol";
import { parseQuickConnect } from "./connect-url";

type ConnectionStatus = "idle" | "connecting" | "connected" | "closed" | "error";

const terminalHost = ref<HTMLDivElement | null>(null);
const connectDialog = ref<HTMLDialogElement | null>(null);
const knownHostsDialog = ref<HTMLDialogElement | null>(null);
const promptDialog = ref<HTMLDialogElement | null>(null);
const confirmDialog = ref<HTMLDialogElement | null>(null);
const promptInputEl = ref<HTMLInputElement | null>(null);
const mobileSessionsOpen = ref(false);
const mobileInspectorOpen = ref(false);
const status = ref<ConnectionStatus>("connecting");
const statusMessage = ref("Opening demo session");
const activeHost = ref("demo");
const activePort = ref(22);
const activeUser = ref("demo");
const hostFingerprint = ref<string | null>(null);
const demoSession = ref(true);
const activeProtocol = ref<ConnectionProtocol>("demo");
const activeAuthMethod = ref<SshAuthMethod>("password");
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
const profileImportInput = ref<HTMLInputElement | null>(null);
const gatewayToken = ref("");
const savedProfiles = ref<SessionProfile[]>([]);
const knownHosts = ref<KnownHost[]>([]);
const knownHostsError = ref<string | null>(null);
const updateStatus = ref<UpdateStatus | null>(null);
const appVersion = ref("");
const formError = ref<string | null>(null);
const quickConnectInput = ref("");
const activePolicy = ref<"strict" | "trust_on_first_use">("strict");
const activeFingerprint = ref("");
const activeTerminal = ref("xterm-256color");
const promptInput = ref("");
const promptRequest = ref<{
  title: string;
  resolve: (value: string | null) => void;
} | null>(null);
const confirmRequest = ref<{
  title: string;
  message: string;
  resolve: (value: boolean) => void;
} | null>(null);

const form = ref({
  protocol: "ssh" as ConnectionProtocol,
  authMethod: "password" as SshAuthMethod,
  host: "",
  port: 22,
  username: "root",
  password: "",
  privateKey: "",
  passphrase: "",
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

interface SessionProfile {
  id: string;
  name: string;
  folder?: string;
  tags: string[];
  protocol: ConnectionProtocol;
  host: string;
  port: number;
  username: string;
  auth_method: SshAuthMethod;
  host_key_policy: "strict" | "trust_on_first_use";
  expected_fingerprint?: string;
  terminal: string;
  cols: number;
  rows: number;
  created_unix: number;
  updated_unix: number;
}

interface AndroidDownloadBridge {
  beginDownload(name: string): boolean;
  appendChunk(base64: string): boolean;
  finishDownload(): string;
  abortDownload(): void;
}

interface UpdateStatus {
  configured: boolean;
  current_version: string;
  latest_version?: string;
  update_available: boolean;
  release_url?: string;
  published_at?: string;
}

interface KnownHost {
  host: string;
  port: number;
  fingerprint: string;
  recorded_unix: number;
}

declare global {
  interface Window {
    AndroidCrtDownloads?: AndroidDownloadBridge;
  }
}

const pendingDownloads = new Map<number, PendingDownload>();
const pendingUploads = new Map<number, Uint8Array>();
const cancelledTransfers = new Set<number>();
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
  demoSession.value
    ? "ai-crt://demo"
    : activeProtocol.value === "telnet"
      ? `telnet://${activeHost.value}:${activePort.value}`
      : `${activeUser.value}@${activeHost.value}:${activePort.value}`,
);
const sizeLabel = computed(() => `${terminalSize.value.cols} x ${terminalSize.value.rows}`);
const canSaveProfile = computed(
  () => !demoSession.value && status.value === "connected",
);
const transportDetail = computed(() => {
  if (demoSession.value) {
    return "Protocol validation";
  }
  if (activeProtocol.value === "telnet") {
    return "Clear Telnet";
  }
  return activeAuthMethod.value === "public_key"
    ? "Public key authentication"
    : "Password authentication";
});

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

function showConnectError(message: string) {
  formError.value = message;
  showToast(message);
}

function newUuid(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    crypto.getRandomValues(bytes);
  } else {
    for (let index = 0; index < bytes.length; index += 1) {
      bytes[index] = Math.floor(Math.random() * 256);
    }
  }
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

async function saveWithAndroidBridge(
  bridge: AndroidDownloadBridge,
  chunks: Uint8Array[],
  filename: string,
): Promise<string> {
  if (!bridge.beginDownload(filename)) {
    throw new Error("Android could not create the download file");
  }
  try {
    for (const chunk of chunks) {
      for (let offset = 0; offset < chunk.length; offset += 32 * 1024) {
        const slice = chunk.subarray(offset, offset + 32 * 1024);
        let binary = "";
        for (let index = 0; index < slice.length; index += 0x8000) {
          binary += String.fromCharCode(...slice.subarray(index, index + 0x8000));
        }
        if (!bridge.appendChunk(window.btoa(binary))) {
          throw new Error("Android ran out of space or rejected the download");
        }
        await new Promise((resolve) => window.setTimeout(resolve, 0));
      }
    }
    const savedPath = bridge.finishDownload();
    if (!savedPath) {
      throw new Error("Android did not finalize the download");
    }
    return savedPath;
  } catch (error) {
    bridge.abortDownload();
    throw error;
  }
}

// The Android bridge holds a single open output file, so saves must not
// overlap (for example a file download finishing while a profile export runs).
let androidSaveChain: Promise<void> = Promise.resolve();

function enqueueAndroidSave(
  bridge: AndroidDownloadBridge,
  chunks: Uint8Array[],
  filename: string,
): Promise<string> {
  const run = androidSaveChain.then(() => saveWithAndroidBridge(bridge, chunks, filename));
  androidSaveChain = run.then(
    () => undefined,
    () => undefined,
  );
  return run;
}

function appPrompt(title: string, defaultValue = ""): Promise<string | null> {
  return new Promise((resolve) => {
    promptInput.value = defaultValue;
    promptRequest.value = { title, resolve };
    void nextTick(() => {
      promptDialog.value?.showModal();
      promptInputEl.value?.focus();
      promptInputEl.value?.select();
    });
  });
}

function submitPrompt() {
  const request = promptRequest.value;
  if (!request) {
    return;
  }
  promptDialog.value?.close();
  promptRequest.value = null;
  request.resolve(promptInput.value);
}

function cancelPrompt() {
  const request = promptRequest.value;
  if (!request) {
    return;
  }
  promptDialog.value?.close();
  promptRequest.value = null;
  request.resolve(null);
}

function appConfirm(title: string, message: string): Promise<boolean> {
  return new Promise((resolve) => {
    confirmRequest.value = { title, message, resolve };
    void nextTick(() => {
      confirmDialog.value?.showModal();
    });
  });
}

function resolveConfirm(confirmed: boolean) {
  const request = confirmRequest.value;
  if (!request) {
    return;
  }
  confirmDialog.value?.close();
  confirmRequest.value = null;
  request.resolve(confirmed);
}

function apiHeaders(): Record<string, string> {
  const headers: Record<string, string> = {};
  if (gatewayToken.value) {
    headers["x-ai-crt-token"] = gatewayToken.value;
  }
  return headers;
}

async function apiErrorMessage(response: Response): Promise<string> {
  try {
    const body = (await response.json()) as { message?: string };
    return body.message || `${response.status} ${response.statusText}`;
  } catch {
    return `${response.status} ${response.statusText}`;
  }
}

async function loadAppVersion() {
  try {
    const response = await fetch("/api/v1/info");
    if (!response.ok) {
      return;
    }
    const body = (await response.json()) as { version?: string };
    if (body.version) {
      appVersion.value = body.version;
    }
  } catch {
    // Version display is informational only.
  }
}

async function checkForUpdate() {
  try {
    const response = await fetch("/api/v1/update", {
      headers: apiHeaders(),
    });
    if (!response.ok) {
      return;
    }
    const body = (await response.json()) as UpdateStatus;
    if (body.configured && body.update_available) {
      updateStatus.value = body;
      showToast(`Update available: ${body.latest_version}`);
    }
  } catch {
    // Update checks are optional; an offline gateway simply skips them.
  }
}

async function loadProfiles() {
  try {
    const response = await fetch("/api/v1/profiles", {
      headers: apiHeaders(),
    });
    if (!response.ok) {
      return;
    }
    const body = (await response.json()) as { profiles: SessionProfile[] };
    savedProfiles.value = body.profiles || [];
  } catch {
    // Profile persistence is optional when the gateway is offline.
  }
}

async function exportProfiles() {
  try {
    const response = await fetch("/api/v1/profiles/export", {
      headers: apiHeaders(),
    });
    if (!response.ok) {
      showToast(`Export failed: ${await apiErrorMessage(response)}`);
      return;
    }
    const body = (await response.json()) as { json: string };
    const filename = `ai-crt-profiles-${new Date().toISOString().slice(0, 10)}.json`;
    const androidBridge = window.AndroidCrtDownloads;
    if (androidBridge) {
      const savedPath = await enqueueAndroidSave(
        androidBridge,
        [new TextEncoder().encode(body.json)],
        filename,
      );
      showToast(`Exported ${savedProfiles.value.length} sessions to ${savedPath}`);
      return;
    }
    const blob = new Blob([body.json], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = filename;
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    showToast(`Exported ${savedProfiles.value.length} sessions`);
  } catch (error) {
    showToast(error instanceof Error ? error.message : "Unable to export sessions");
  }
}

function chooseProfileImport() {
  profileImportInput.value?.click();
}

async function importProfiles(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) {
    return;
  }
  if (file.size > 2 * 1024 * 1024) {
    showToast("Profile imports are limited to 2 MiB");
    return;
  }
  try {
    const json = await file.text();
    const response = await fetch("/api/v1/profiles/import", {
      method: "POST",
      headers: {
        "content-type": "application/json",
        ...apiHeaders(),
      },
      body: JSON.stringify({ json, replace: false }),
    });
    if (!response.ok) {
      showToast(`Import failed: ${await apiErrorMessage(response)}`);
      return;
    }
    const result = (await response.json()) as { imported: number };
    await loadProfiles();
    showToast(`Imported ${result.imported} sessions`);
  } catch (error) {
    showToast(error instanceof Error ? error.message : "Unable to import sessions");
  }
}

async function saveCurrentProfile() {
  if (demoSession.value || status.value !== "connected") {
    return;
  }
  const now = Math.floor(Date.now() / 1000);
  const existing = savedProfiles.value.find(
    (profile) =>
      profile.protocol === activeProtocol.value &&
      profile.host === activeHost.value &&
      profile.port === activePort.value &&
      profile.username === activeUser.value,
  );
  const profile: SessionProfile = {
    id: existing?.id || newUuid(),
    name: existing?.name || activeHost.value,
    folder: existing?.folder,
    tags: existing?.tags || [],
    protocol: activeProtocol.value,
    host: activeHost.value,
    port: activePort.value,
    username: activeUser.value,
    auth_method: activeAuthMethod.value,
    host_key_policy: activePolicy.value,
    expected_fingerprint: activeFingerprint.value.trim() || undefined,
    terminal: activeTerminal.value.trim() || "xterm-256color",
    cols: terminalSize.value.cols,
    rows: terminalSize.value.rows,
    created_unix: existing?.created_unix || now,
    updated_unix: now,
  };
  try {
    const response = await fetch("/api/v1/profiles", {
      method: "POST",
      headers: {
        "content-type": "application/json",
        ...apiHeaders(),
      },
      body: JSON.stringify(profile),
    });
    if (!response.ok) {
      showToast(`Save failed: ${await apiErrorMessage(response)}`);
      return;
    }
    await loadProfiles();
    showToast("Session saved");
  } catch (error) {
    showToast(error instanceof Error ? error.message : "Unable to save session");
  }
}

async function deleteProfile(profile: SessionProfile) {
  if (!(await appConfirm("Delete saved session", `Delete saved session "${profile.name}"?`))) {
    return;
  }
  try {
    const response = await fetch(`/api/v1/profiles/${profile.id}`, {
      method: "DELETE",
      headers: apiHeaders(),
    });
    if (!response.ok) {
      showToast(`Delete failed: ${await apiErrorMessage(response)}`);
      return;
    }
    savedProfiles.value = savedProfiles.value.filter((item) => item.id !== profile.id);
  } catch (error) {
    showToast(error instanceof Error ? error.message : "Unable to delete session");
  }
}

function openProfile(profile: SessionProfile) {
  form.value.protocol = profile.protocol;
  form.value.host = profile.host;
  form.value.port = profile.port;
  form.value.username = profile.username;
  form.value.authMethod = profile.auth_method || "password";
  form.value.password = "";
  form.value.privateKey = "";
  form.value.passphrase = "";
  form.value.terminal = profile.terminal || "xterm-256color";
  form.value.policy = profile.host_key_policy || "strict";
  form.value.fingerprint = profile.expected_fingerprint || "";
  form.value.token = gatewayToken.value;
  openConnectDialog();
}

async function loadKnownHosts(showError = false) {
  try {
    const response = await fetch("/api/v1/known-hosts", {
      headers: apiHeaders(),
    });
    if (!response.ok) {
      const message = await apiErrorMessage(response);
      knownHostsError.value = message;
      if (showError) {
        showToast(`Host keys unavailable: ${message}`);
      }
      return;
    }
    const body = (await response.json()) as { hosts: KnownHost[] };
    knownHosts.value = body.hosts || [];
    knownHostsError.value = null;
  } catch (error) {
    const message = error instanceof Error ? error.message : "Unable to load host keys";
    knownHostsError.value = message;
    if (showError) {
      showToast(message);
    }
  }
}

async function openKnownHosts() {
  await loadKnownHosts(true);
  knownHostsDialog.value?.showModal();
}

async function deleteKnownHost(entry: KnownHost) {
  if (
    !(await appConfirm(
      "Forget host key",
      `Forget the host key for ${entry.host}:${entry.port}?`,
    ))
  ) {
    return;
  }
  const query = new URLSearchParams({
    host: entry.host,
    port: String(entry.port),
  });
  try {
    const response = await fetch(`/api/v1/known-hosts?${query}`, {
      method: "DELETE",
      headers: apiHeaders(),
    });
    if (!response.ok) {
      showToast(`Delete failed: ${await apiErrorMessage(response)}`);
      return;
    }
    knownHosts.value = knownHosts.value.filter(
      (host) => host.host !== entry.host || host.port !== entry.port,
    );
    showToast("Host key forgotten");
  } catch (error) {
    showToast(error instanceof Error ? error.message : "Unable to delete host key");
  }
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
  cancelledTransfers.clear();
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

function remoteChildPath(directory: string, name: string): string {
  const base = directory.replace(/\/+$/, "");
  if (base === "" || base === ".") {
    return name;
  }
  if (base === "/") {
    return `/${name}`;
  }
  return `${base}/${name}`;
}

function validLeafName(value: string | null): string | null {
  const name = value?.trim() || "";
  if (
    !name ||
    name === "." ||
    name === ".." ||
    name.length > 255 ||
    /[\/\0]/.test(name)
  ) {
    showToast("Name must be 1-255 characters without path separators");
    return null;
  }
  return name;
}

function loadParentDirectory() {
  loadFiles(parentPath(filePath.value));
}

async function createDirectory() {
  if (!sftpAvailable.value || status.value !== "connected") {
    return;
  }
  const name = validLeafName(await appPrompt("New folder name"));
  if (!name) {
    return;
  }
  sendFileCommand({
    action: "mkdir",
    request_id: nextFileRequestId(),
    path: remoteChildPath(filePath.value, name),
  });
}

async function renameSelected() {
  const entry = selectedFile.value;
  if (!entry || !sftpAvailable.value) {
    return;
  }
  const name = validLeafName(await appPrompt("Rename to", entry.name));
  if (!name || name === entry.name) {
    return;
  }
  sendFileCommand({
    action: "rename",
    request_id: nextFileRequestId(),
    from: entry.path,
    to: remoteChildPath(filePath.value, name),
  });
}

async function deleteSelected() {
  const entry = selectedFile.value;
  if (!entry || !sftpAvailable.value) {
    return;
  }
  if (!(await appConfirm("Delete remote item", `Delete remote ${entry.kind} "${entry.name}"?`))) {
    return;
  }
  sendFileCommand({
    action: "remove",
    request_id: nextFileRequestId(),
    path: entry.path,
  });
}

function selectFileEntry(entry: FileEntry) {
  selectedFile.value = entry;
}

function openFileEntry(entry: FileEntry) {
  if (entry.kind === "directory") {
    loadFiles(entry.path);
  } else {
    selectedFile.value = entry;
  }
}

function openSelectedDirectory() {
  const entry = selectedFile.value;
  if (entry?.kind === "directory") {
    loadFiles(entry.path);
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
  const targetPath = remoteChildPath(filePath.value, file.name);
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
    if (!pendingUploads.has(requestId) || cancelledTransfers.has(requestId)) {
      cancelledTransfers.delete(requestId);
      return;
    }
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      pendingUploads.delete(requestId);
      cancelledTransfers.delete(requestId);
      transferLabel.value = null;
      fileError.value = "session transport closed during upload";
      return;
    }
    while (socket.bufferedAmount > 1024 * 1024) {
      if (!pendingUploads.has(requestId) || cancelledTransfers.has(requestId)) {
        cancelledTransfers.delete(requestId);
        return;
      }
      await new Promise((resolve) => window.setTimeout(resolve, 10));
    }
    const chunk = bytes.slice(offset, offset + FILE_CHUNK_SIZE);
    if (!sendFrame(FrameKind.FileProgress, chunk, requestId)) {
      pendingUploads.delete(requestId);
      cancelledTransfers.delete(requestId);
      transferLabel.value = null;
      return;
    }
    offset += chunk.length;
    transferLabel.value = `Uploading ${Math.min(100, Math.round((offset / bytes.length) * 100))}%`;
    await new Promise((resolve) => window.setTimeout(resolve, 0));
  }
  pendingUploads.delete(requestId);
  cancelledTransfers.delete(requestId);
  sendFileCommand({ action: "upload_finish", request_id: requestId });
}

async function completeDownload(requestId: number) {
  const transfer = pendingDownloads.get(requestId);
  if (!transfer) {
    return;
  }
  pendingDownloads.delete(requestId);
  cancelledTransfers.delete(requestId);
  if (transfer.received !== transfer.size) {
    transferLabel.value = null;
    fileError.value = `Download size mismatch: received ${transfer.received} of ${transfer.size} bytes`;
    showToast(fileError.value);
    return;
  }
  const filename = transfer.path.split("/").filter(Boolean).pop() || "download.bin";
  const androidBridge = window.AndroidCrtDownloads;
  if (androidBridge) {
    try {
      const savedPath = await enqueueAndroidSave(androidBridge, transfer.chunks, filename);
      transferLabel.value = null;
      showToast(`Saved to ${savedPath}`);
    } catch (error) {
      transferLabel.value = null;
      fileError.value = error instanceof Error ? error.message : "Android download failed";
      showToast(fileError.value);
    }
    return;
  }
  const blob = new Blob(transfer.chunks as BlobPart[], {
    type: "application/octet-stream",
  });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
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
    cancelledTransfers.add(response.request_id);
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
      void completeDownload(response.request_id);
      break;
    case "upload_ready":
      void sendUploadChunks(response.request_id);
      break;
    case "upload_complete":
      cancelledTransfers.delete(response.request_id);
      transferLabel.value = null;
      loadFiles(filePath.value);
      break;
    case "cancel":
      if (pendingUploads.delete(response.request_id)) {
        cancelledTransfers.add(response.request_id);
      }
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
  activeProtocol.value = request.protocol || "ssh";
  demoSession.value = activeProtocol.value === "demo" || request.host === "demo";
  activeHost.value = request.host;
  activePort.value = request.port;
  activeUser.value = request.username;
  activeAuthMethod.value = request.auth_method || "password";
  activePolicy.value =
    request.host_key_policy === "trust_on_first_use" ? "trust_on_first_use" : "strict";
  activeFingerprint.value = request.expected_fingerprint || "";
  activeTerminal.value = request.terminal || "xterm-256color";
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
      activeProtocol.value = result.protocol || activeProtocol.value;
      statusMessage.value = result.demo
        ? "Demo shell"
        : activeProtocol.value === "telnet"
          ? "Telnet session"
          : "SSH2 encrypted session";
      hostFingerprint.value = result.host_fingerprint || null;
      sftpAvailable.value = Boolean(result.sftp_available);
      if (result.demo) {
        activeUser.value = "demo";
        activeHost.value = "demo";
        activePort.value = 0;
      } else {
        void loadProfiles();
        void loadKnownHosts();
        if (sftpAvailable.value) {
          resetFileBrowser();
          loadFiles(".");
        }
      }
      formError.value = null;
      if (!connectDialog.value?.open) {
        form.value.password = "";
        form.value.privateKey = "";
        form.value.passphrase = "";
        terminal?.focus();
      }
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
  const token = (gatewayToken.value || form.value.token).trim();
  if (token) {
    gatewayToken.value = token;
  }
  await openConnection({
    protocol: "demo",
    host: "demo",
    port: 0,
    username: "demo",
    cols: currentSize().cols,
    rows: currentSize().rows,
    terminal: "xterm-256color",
    host_key_policy: "trust_on_first_use",
    ...(token ? { auth_token: token } : {}),
  });
}

async function connectFromForm() {
  formError.value = null;
  const protocol = form.value.protocol;
  const host = form.value.host.trim();
  if (!host) {
    showConnectError("Host is required");
    return;
  }
  if (!Number.isInteger(form.value.port) || form.value.port < 1 || form.value.port > 65535) {
    showConnectError("Port must be between 1 and 65535");
    return;
  }
  if (
    protocol === "ssh" &&
    form.value.policy === "strict" &&
    !form.value.fingerprint.trim()
  ) {
    showConnectError("Strict host-key policy requires a SHA-256 fingerprint");
    return;
  }
  if (protocol === "ssh") {
    if (!form.value.username.trim()) {
      showConnectError("Username is required");
      return;
    }
    if (form.value.authMethod === "password" && !form.value.password) {
      showConnectError("Password is required");
      return;
    }
    if (form.value.authMethod === "public_key" && !form.value.privateKey.trim()) {
      showConnectError("Private key is required");
      return;
    }
  }
  const size = currentSize();
  const token = form.value.token.trim();
  const request: ConnectRequest = {
    protocol,
    auth_method: form.value.authMethod,
    host,
    port: form.value.port,
    username: protocol === "ssh" ? form.value.username.trim() : "",
    cols: size.cols,
    rows: size.rows,
    terminal: form.value.terminal.trim() || "xterm-256color",
    host_key_policy: form.value.policy,
  };
  if (protocol === "ssh" && form.value.authMethod === "password") {
    request.password = form.value.password;
  } else if (protocol === "ssh") {
    request.private_key = form.value.privateKey;
    if (form.value.passphrase) {
      request.passphrase = form.value.passphrase;
    }
  }
  if (token) {
    request.auth_token = token;
  }
  gatewayToken.value = token;
  if (protocol === "ssh" && form.value.fingerprint.trim()) {
    request.expected_fingerprint = form.value.fingerprint.trim();
  }
  connectDialog.value?.close();
  mobileSessionsOpen.value = false;
  await openConnection(request);
}

function onProtocolChange() {
  if (form.value.protocol === "telnet" && form.value.port === 22) {
    form.value.port = 23;
  } else if (form.value.protocol === "ssh" && form.value.port === 23) {
    form.value.port = 22;
  }
}

function openConnectDialog() {
  formError.value = null;
  connectDialog.value?.showModal();
  mobileSessionsOpen.value = false;
  nextTick(() => {
    document.getElementById("host-input")?.focus();
  });
}

function applyQuickConnect() {
  const parsed = parseQuickConnect(quickConnectInput.value);
  if (!parsed) {
    showConnectError(
      "Enter ssh://user@host:port, telnet://host[:port], or user@host[:port]",
    );
    return;
  }
  formError.value = null;
  form.value.protocol = parsed.protocol;
  form.value.host = parsed.host;
  form.value.port = parsed.port;
  if (parsed.username) {
    form.value.username = parsed.username;
  }
  quickConnectInput.value = "";
  nextTick(() => {
    document
      .getElementById(parsed.protocol === "ssh" ? "password-input" : "host-input")
      ?.focus();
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
  void loadProfiles();
  void checkForUpdate();
  void loadAppVersion();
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

// ---- SecureCRT-style menu bar, command window and zoom --------------------
const menuOpen = ref<string | null>(null);
const commandText = ref("");
const commandWindowOpen = ref(true);
const terminalZoom = ref(14);

function toggleMenu(label: string) {
  menuOpen.value = menuOpen.value === label ? null : label;
}
function terminalSelection(): string {
  try {
    return terminal && terminal.hasSelection() ? terminal.getSelection() : "";
  } catch {
    return "";
  }
}
async function copySelection() {
  const text = terminalSelection();
  if (!text) {
    showToast("没有选中的终端文本");
    return;
  }
  try {
    await navigator.clipboard.writeText(text);
    showToast("已复制到剪贴板");
  } catch {
    showToast("剪贴板不可用");
  }
}
async function pasteToTerminal() {
  if (status.value !== "connected") {
    showToast("请先连接会话");
    return;
  }
  try {
    const text = await navigator.clipboard.readText();
    if (text) {
      sendFrame(FrameKind.PtyInput, encodeText(text));
    }
  } catch {
    showToast("剪贴板不可用");
  }
}
function selectAllTerminal() {
  try {
    terminal?.selectAll();
  } catch {
    // ignore
  }
}
function applyZoom() {
  if (terminal) {
    terminal.options.fontSize = terminalZoom.value;
  }
}
function zoomIn() {
  terminalZoom.value = Math.min(32, terminalZoom.value + 1);
  applyZoom();
}
function zoomOut() {
  terminalZoom.value = Math.max(8, terminalZoom.value - 1);
  applyZoom();
}
function zoomReset() {
  terminalZoom.value = 14;
  applyZoom();
}
function sendCommandToActive() {
  const text = commandText.value;
  if (!text.trim()) {
    return;
  }
  if (status.value !== "connected") {
    showToast("没有活动会话，无法发送命令");
    return;
  }
  sendFrame(FrameKind.PtyInput, encodeText(text + "\r"));
  commandText.value = "";
}
function toggleCommandWindow() {
  commandWindowOpen.value = !commandWindowOpen.value;
}
function aboutDialog() {
  showToast(`AI CRT v${appVersion.value || "0.2.0"} · protocol v1`);
}
const appMenus = computed(() => [
  {
    label: "文件(&F)",
    items: [
      { label: "连接(&C)...", shortcut: "Alt+C", action: openConnectDialog },
      { label: "断开(&D)", shortcut: "", action: disconnect },
      { label: "重新连接(&R)", shortcut: "", action: reconnect },
      { label: "连接演示会话(&E)", shortcut: "", action: connectDemo },
    ],
  },
  {
    label: "编辑(&E)",
    items: [
      { label: "复制(&C)", shortcut: "Ctrl+Shift+C", action: copySelection },
      { label: "粘贴(&P)", shortcut: "Ctrl+Shift+V", action: pasteToTerminal },
      { label: "全选(&A)", shortcut: "", action: selectAllTerminal },
    ],
  },
  {
    label: "查看(&V)",
    items: [
      { label: "放大(&I)", shortcut: "Ctrl++", action: zoomIn },
      { label: "缩小(&O)", shortcut: "Ctrl+-", action: zoomOut },
      { label: "重置缩放(&R)", shortcut: "Ctrl+0", action: zoomReset },
      { label: "会话管理器(&S)", shortcut: "Alt+M", action: toggleSessions },
      { label: "检查器(&P)", shortcut: "", action: toggleInspector },
    ],
  },
  {
    label: "选项(&O)",
    items: [
      { label: "已知主机(&K)...", shortcut: "", action: openKnownHosts },
      { label: "保存当前会话(&S)", shortcut: "", action: saveCurrentProfile },
      { label: "导出会话(&E)...", shortcut: "", action: exportProfiles },
    ],
  },
  {
    label: "传输(&T)",
    items: [
      { label: "刷新远程目录(&R)", shortcut: "", action: loadFiles },
      { label: "下载所选(&D)", shortcut: "", action: downloadSelected },
      { label: "上传文件(&U)...", shortcut: "", action: chooseUpload },
    ],
  },
  {
    label: "工具(&T)",
    items: [
      { label: "命令窗口(&C)", shortcut: "Alt+G", action: toggleCommandWindow },
      { label: "检查更新(&U)", shortcut: "", action: checkForUpdate },
    ],
  },
  {
    label: "窗口(&W)",
    items: [
      { label: "切换会话面板(&S)", shortcut: "", action: toggleSessions },
      { label: "切换检查器(&I)", shortcut: "", action: toggleInspector },
    ],
  },
  {
    label: "帮助(&H)",
    items: [{ label: "关于 AI CRT(&A)", shortcut: "", action: aboutDialog }],
  },
]);
function runMenuItem(item: { action: () => void | Promise<void> }) {
  menuOpen.value = null;
  void item.action();
}

</script>

<template>
  <div class="app-shell" @click="menuOpen = null">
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
    <nav class="menubar" aria-label="主菜单">
      <div v-for="menu in appMenus" :key="menu.label" class="menu-root">
        <button
          type="button"
          class="menu-trigger"
          :class="{ open: menuOpen === menu.label }"
          @click.stop="toggleMenu(menu.label)"
        >
          {{ menu.label }}
        </button>
        <div v-if="menuOpen === menu.label" class="menu-dropdown" @click.stop>
          <button
            v-for="item in menu.items"
            :key="item.label"
            type="button"
            class="menu-item"
            @click="runMenuItem(item)"
          >
            <span>{{ item.label }}</span>
            <span class="menu-shortcut">{{ item.shortcut }}</span>
          </button>
        </div>
      </div>
    </nav>

    <div v-if="updateStatus?.update_available" class="update-banner" role="status">
      <Download :size="15" />
      <span>
        New version <strong>{{ updateStatus.latest_version }}</strong> is available
        (current {{ updateStatus.current_version }}).
      </span>
      <a
        v-if="updateStatus.release_url"
        :href="updateStatus.release_url"
        target="_blank"
        rel="noopener noreferrer"
      >
        Release notes
      </a>
      <button
        type="button"
        class="mini-button"
        aria-label="Dismiss update notice"
        @click="updateStatus = null"
      >
        <X :size="13" />
      </button>
    </div>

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

        <section class="saved-sessions" aria-label="Saved sessions">
          <div class="saved-heading">
            <span>Saved sessions</span>
            <div class="saved-tools">
              <button
                class="mini-button"
                type="button"
                aria-label="Known hosts"
                title="Known hosts"
                @click="openKnownHosts"
              >
                <KeyRound :size="13" />
              </button>
              <button
                class="mini-button"
                type="button"
                aria-label="Import saved sessions"
                title="Import sessions"
                @click="chooseProfileImport"
              >
                <Upload :size="13" />
              </button>
              <button
                class="mini-button"
                type="button"
                aria-label="Export saved sessions"
                title="Export sessions"
                :disabled="savedProfiles.length === 0"
                @click="exportProfiles"
              >
                <Download :size="13" />
              </button>
            </div>
          </div>
          <div v-if="savedProfiles.length === 0" class="saved-empty">
            No saved sessions
          </div>
          <div v-else class="saved-list">
            <div
              v-for="profile in savedProfiles"
              :key="profile.id"
              class="saved-row"
            >
              <button
                class="session-item saved-item"
                type="button"
                :title="`Open ${profile.name}`"
                @click="openProfile(profile)"
              >
                <span class="session-icon">
                  <Server v-if="profile.protocol === 'ssh'" :size="15" />
                  <SquareTerminal v-else :size="15" />
                </span>
                <span class="session-copy">
                  <span class="session-name">{{ profile.name }}</span>
                  <span class="session-meta">
                    {{ profile.protocol.toUpperCase() }} · {{ profile.host }}:{{ profile.port }}
                  </span>
                </span>
              </button>
              <button
                class="mini-button saved-delete"
                type="button"
                :aria-label="`Delete ${profile.name}`"
                :title="`Delete ${profile.name}`"
                @click="deleteProfile(profile)"
              >
                <Trash2 :size="13" />
              </button>
            </div>
          </div>
          <input
            ref="profileImportInput"
            class="visually-hidden"
            type="file"
            accept="application/json,.json"
            @change="importProfiles"
          />
        </section>

        <div class="sessions-footer">
          <button
            class="secondary-action save-session-action"
            type="button"
            :disabled="!canSaveProfile"
            @click="saveCurrentProfile"
          >
            <BookmarkPlus :size="15" />
            Save current session
          </button>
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
        <div v-if="commandWindowOpen" class="command-window" aria-label="发送命令到活动会话">
          <span class="command-label">发送命令到活动会话</span>
          <input
            v-model="commandText"
            class="command-input"
            type="text"
            placeholder="输入要发送到活动会话的命令，按 Enter 发送"
            @keydown.enter.prevent="sendCommandToActive"
          />
          <button type="button" class="command-send" @click="sendCommandToActive">发送</button>
        </div>
        <footer class="statusbar">
          <span class="statusbar-item">
            <Wifi v-if="status === 'connected'" :size="13" />
            <WifiOff v-else :size="13" />
            {{ statusMessage }}
          </span>
          <span class="statusbar-spacer"></span>
          <span class="statusbar-item">UTF-8</span>
          <span class="statusbar-item">{{ activeProtocol.toUpperCase() }}</span>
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
              <strong>{{
                demoSession
                  ? "Demo shell"
                  : activeProtocol === "telnet"
                    ? "Telnet"
                    : "SSH2"
              }}</strong>
              <span>{{ transportDetail }}</span>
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
                aria-label="Open selected directory"
                title="Open directory"
                :disabled="!sftpAvailable || selectedFile?.kind !== 'directory' || Boolean(transferLabel)"
                @click="openSelectedDirectory"
              >
                <FolderOpen :size="14" />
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
              <button
                class="mini-button"
                aria-label="Create folder"
                title="Create folder"
                :disabled="!sftpAvailable || filesLoading || Boolean(transferLabel)"
                @click="createDirectory"
              >
                <FolderPlus :size="14" />
              </button>
              <button
                class="mini-button"
                aria-label="Rename selected item"
                title="Rename"
                :disabled="!selectedFile || Boolean(transferLabel)"
                @click="renameSelected"
              >
                <Pencil :size="14" />
              </button>
              <button
                class="mini-button"
                aria-label="Delete selected item"
                title="Delete"
                :disabled="!selectedFile || Boolean(transferLabel)"
                @click="deleteSelected"
              >
                <Trash2 :size="14" />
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
              @click="selectFileEntry(entry)"
              @dblclick="openFileEntry(entry)"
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
          <span>ai-crt {{ appVersion ? `v${appVersion}` : "" }} · protocol v1</span>
          <span>seq {{ lastSequence }}</span>
        </div>
      </aside>
    </div>

    <dialog ref="connectDialog" class="connect-dialog">
      <form method="dialog" class="connect-form" @submit.prevent="connectFromForm">
        <div class="dialog-heading">
          <div>
            <span class="eyebrow">{{ form.protocol === "telnet" ? "TELNET" : "SSH2" }}</span>
            <h2>New connection</h2>
          </div>
          <button type="button" class="icon-button" aria-label="Close" @click="connectDialog?.close()">
            <X :size="18" />
          </button>
        </div>

        <label class="field quick-connect-field">
          <span>Quick connect</span>
          <input
            v-model="quickConnectInput"
            autocomplete="off"
            spellcheck="false"
            placeholder="ssh://user@host:port, telnet://host, or user@host"
            @keydown.enter.prevent="applyQuickConnect"
          />
        </label>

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

        <div
          class="form-grid two"
          :class="{ 'single-column': form.protocol === 'telnet' }"
        >
          <label class="field">
            <span>Protocol</span>
            <select v-model="form.protocol" @change="onProtocolChange">
              <option value="ssh">SSH2</option>
              <option value="telnet">Telnet</option>
            </select>
          </label>
          <label v-if="form.protocol === 'ssh'" class="field">
            <span>Username</span>
            <input
              v-model.trim="form.username"
              autocomplete="username"
            />
          </label>
        </div>

        <div v-if="form.protocol === 'ssh'" class="form-grid single-column">
          <label class="field">
            <span>Authentication</span>
            <select v-model="form.authMethod">
              <option value="password">Password</option>
              <option value="public_key">Public key</option>
            </select>
          </label>
          <label v-if="form.authMethod === 'password'" class="field">
            <span>Password</span>
            <input
              id="password-input"
              v-model="form.password"
              type="password"
              autocomplete="current-password"
            />
          </label>
          <template v-else>
            <label class="field">
              <span>Private key</span>
              <textarea
                v-model="form.privateKey"
                autocomplete="off"
                spellcheck="false"
                placeholder="-----BEGIN OPENSSH PRIVATE KEY-----"
              ></textarea>
            </label>
            <label class="field">
              <span>Passphrase</span>
              <input v-model="form.passphrase" type="password" autocomplete="off" />
            </label>
          </template>
        </div>

        <details class="advanced">
          <summary>
            <Settings2 :size="15" />
            Advanced
          </summary>
          <div class="advanced-body">
            <label class="field">
              <span>Terminal</span>
              <input v-model.trim="form.terminal" autocomplete="off" list="terminal-presets" />
              <datalist id="terminal-presets">
                <option value="xterm-256color"></option>
                <option value="xterm"></option>
                <option value="vt100"></option>
                <option value="vt102"></option>
                <option value="vt220"></option>
                <option value="vt320"></option>
                <option value="vt400"></option>
                <option value="ansi"></option>
                <option value="linux"></option>
                <option value="scoansi"></option>
                <option value="wyse50"></option>
                <option value="wyse60"></option>
                <option value="dumb"></option>
              </datalist>
            </label>
            <label v-if="form.protocol === 'ssh'" class="field">
              <span>Host key policy</span>
              <select v-model="form.policy">
                <option value="strict">Strict</option>
                <option value="trust_on_first_use">Trust on first use</option>
              </select>
            </label>
            <label v-if="form.protocol === 'ssh'" class="field fingerprint-field">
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

        <p v-if="formError" class="form-error" role="alert">{{ formError }}</p>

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

    <dialog ref="knownHostsDialog" class="connect-dialog known-hosts-dialog">
      <div class="connect-form">
        <div class="dialog-heading">
          <div>
            <span class="eyebrow">TRUST STORE</span>
            <h2>Known hosts</h2>
          </div>
          <button
            type="button"
            class="icon-button"
            aria-label="Close"
            @click="knownHostsDialog?.close()"
          >
            <X :size="18" />
          </button>
        </div>
        <p class="dialog-note">
          Host keys are pinned after the first verified connection. Forgetting a
          key makes the next connection verify the host again.
        </p>
        <p v-if="knownHostsError" class="form-error" role="alert">
          Host keys unavailable: {{ knownHostsError }}
        </p>
        <div v-else-if="knownHosts.length === 0" class="saved-empty">
          No pinned host keys yet
        </div>
        <div v-else class="known-hosts-list" role="list">
          <div
            v-for="entry in knownHosts"
            :key="`${entry.host}:${entry.port}`"
            class="known-host-row"
            role="listitem"
          >
            <span class="known-host-copy">
              <span class="known-host-name">{{ entry.host }}:{{ entry.port }}</span>
              <span class="known-host-fingerprint">SHA256:{{ entry.fingerprint }}</span>
            </span>
            <button
              class="mini-button known-host-delete"
              type="button"
              :aria-label="`Forget ${entry.host}:${entry.port}`"
              :title="`Forget ${entry.host}:${entry.port}`"
              @click="deleteKnownHost(entry)"
            >
              <Trash2 :size="13" />
            </button>
          </div>
        </div>
        <div class="dialog-actions">
          <button type="button" class="secondary-action" @click="knownHostsDialog?.close()">
            Close
          </button>
        </div>
      </div>
    </dialog>

    <dialog
      ref="promptDialog"
      class="connect-dialog prompt-dialog"
      @cancel.prevent="cancelPrompt"
    >
      <form class="connect-form" @submit.prevent="submitPrompt">
        <div class="dialog-heading">
          <div>
            <span class="eyebrow">INPUT</span>
            <h2>{{ promptRequest?.title }}</h2>
          </div>
        </div>
        <label class="field">
          <span>Name</span>
          <input
            ref="promptInputEl"
            v-model="promptInput"
            autocomplete="off"
            spellcheck="false"
          />
        </label>
        <div class="dialog-actions">
          <button type="button" class="secondary-action" @click="cancelPrompt">
            Cancel
          </button>
          <button type="submit" class="primary-action confirm">OK</button>
        </div>
      </form>
    </dialog>

    <dialog
      ref="confirmDialog"
      class="connect-dialog prompt-dialog"
      @cancel.prevent="resolveConfirm(false)"
    >
      <div class="connect-form">
        <div class="dialog-heading">
          <div>
            <span class="eyebrow">CONFIRM</span>
            <h2>{{ confirmRequest?.title }}</h2>
          </div>
        </div>
        <p class="dialog-note">{{ confirmRequest?.message }}</p>
        <div class="dialog-actions">
          <button
            type="button"
            class="secondary-action"
            @click="resolveConfirm(false)"
          >
            Cancel
          </button>
          <button
            type="button"
            class="primary-action danger"
            @click="resolveConfirm(true)"
          >
            Confirm
          </button>
        </div>
      </div>
    </dialog>

    <Transition name="toast">
      <div v-if="toast" class="toast" role="alert">
        <span>{{ toast }}</span>
        <button aria-label="Dismiss" @click="toast = null"><X :size="15" /></button>
      </div>
    </Transition>
  </div>
</template>
