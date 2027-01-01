import type { ConnectionProtocol } from "./protocol";

export type QuickConnectProtocol = Exclude<ConnectionProtocol, "demo">;

export interface QuickConnect {
  protocol: QuickConnectProtocol;
  host: string;
  port: number;
  username: string;
}

const DEFAULT_PORTS: Record<QuickConnectProtocol, number> = { ssh: 22, telnet: 23 };

/**
 * Parse a quick-connect string into connection-form fields.
 *
 * Accepted forms:
 *   ssh://user@host:port        sftp://user@host (SSH transport)
 *   telnet://host[:port]        user@host[:port]        host[:port]
 *   ssh://[2001:db8::1]:2222    (IPv6 literals in brackets)
 *
 * URLs with an embedded password (`user:password@host`) are rejected so that
 * secrets never end up in form state, history, or logs. Returns null for any
 * malformed or unsupported input.
 */
export function parseQuickConnect(input: string): QuickConnect | null {
  const text = input.trim();
  if (!text) {
    return null;
  }

  let protocol: QuickConnectProtocol = "ssh";
  let rest = text;
  const scheme = /^([a-zA-Z][a-zA-Z0-9+.-]*):\/\/(.*)$/.exec(text);
  if (scheme) {
    const name = scheme[1].toLowerCase();
    if (name === "ssh" || name === "sftp") {
      protocol = "ssh";
    } else if (name === "telnet") {
      protocol = "telnet";
    } else {
      return null;
    }
    rest = scheme[2];
  }
  rest = rest.split(/[/?#]/, 1)[0];
  if (!rest) {
    return null;
  }

  let username = "";
  const at = rest.lastIndexOf("@");
  if (at >= 0) {
    const userinfo = rest.slice(0, at);
    if (userinfo.includes(":")) {
      return null;
    }
    try {
      username = decodeURIComponent(userinfo);
    } catch {
      return null;
    }
    if (!username || username.length > 255 || /[\s\u0000-\u001f\u007f]/.test(username)) {
      return null;
    }
    rest = rest.slice(at + 1);
  }

  let host = rest;
  let port = DEFAULT_PORTS[protocol];
  let bracketed = false;
  if (rest.startsWith("[")) {
    const close = rest.indexOf("]");
    if (close < 0) {
      return null;
    }
    host = rest.slice(1, close);
    bracketed = true;
    const tail = rest.slice(close + 1);
    if (tail.startsWith(":")) {
      const parsed = parsePort(tail.slice(1));
      if (parsed === null) {
        return null;
      }
      port = parsed;
    } else if (tail !== "") {
      return null;
    }
  } else {
    const colon = rest.lastIndexOf(":");
    if (colon >= 0) {
      host = rest.slice(0, colon);
      const parsed = parsePort(rest.slice(colon + 1));
      if (parsed === null) {
        return null;
      }
      port = parsed;
    }
  }

  if (!isValidHost(host, bracketed)) {
    return null;
  }
  return { protocol, host, port, username };
}

function parsePort(text: string): number | null {
  if (!/^\d{1,5}$/.test(text)) {
    return null;
  }
  const port = Number(text);
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    return null;
  }
  return port;
}

function isValidHost(host: string, bracketed: boolean): boolean {
  if (!host || host.length > 255) {
    return false;
  }
  if (/[\s\u0000-\u001f\u007f/\\]/.test(host)) {
    return false;
  }
  if (bracketed) {
    return /^[0-9a-fA-F:.]+(%[A-Za-z0-9_.-]+)?$/.test(host);
  }
  return !host.includes(":") && !host.includes("@");
}
