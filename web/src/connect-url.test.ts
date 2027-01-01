import assert from "node:assert/strict";
import test from "node:test";

import { parseQuickConnect } from "./connect-url.ts";

test("parses ssh URLs with user and explicit port", () => {
  assert.deepEqual(parseQuickConnect("ssh://ops@server.example.com:2222"), {
    protocol: "ssh",
    host: "server.example.com",
    port: 2222,
    username: "ops",
  });
  assert.deepEqual(parseQuickConnect("sftp://ops@server.example.com"), {
    protocol: "ssh",
    host: "server.example.com",
    port: 22,
    username: "ops",
  });
});

test("parses telnet URLs with default and explicit ports", () => {
  assert.deepEqual(parseQuickConnect("telnet://10.0.0.5"), {
    protocol: "telnet",
    host: "10.0.0.5",
    port: 23,
    username: "",
  });
  assert.deepEqual(parseQuickConnect("telnet://10.0.0.5:2323"), {
    protocol: "telnet",
    host: "10.0.0.5",
    port: 2323,
    username: "",
  });
});

test("parses bare user@host and host strings as ssh", () => {
  assert.deepEqual(parseQuickConnect("ops@server.example.com:2200"), {
    protocol: "ssh",
    host: "server.example.com",
    port: 2200,
    username: "ops",
  });
  assert.deepEqual(parseQuickConnect("server.example.com"), {
    protocol: "ssh",
    host: "server.example.com",
    port: 22,
    username: "",
  });
});

test("parses bracketed IPv6 literals and strips paths and queries", () => {
  assert.deepEqual(parseQuickConnect("ssh://ops@[2001:db8::1]:2222"), {
    protocol: "ssh",
    host: "2001:db8::1",
    port: 2222,
    username: "ops",
  });
  assert.deepEqual(parseQuickConnect("  ssh://ops@host.example:22/some/path?x=1  "), {
    protocol: "ssh",
    host: "host.example",
    port: 22,
    username: "ops",
  });
});

test("decodes percent-encoded usernames", () => {
  const parsed = parseQuickConnect("ssh://%E8%BF%90%E7%BB%B4@host.example");
  assert.equal(parsed?.username, "运维");
});

test("rejects embedded passwords, unsupported schemes and malformed input", () => {
  for (const input of [
    "",
    "   ",
    "ssh://user:password@host.example",
    "http://host.example",
    "ftp://host.example",
    "ssh://host:0",
    "ssh://host:99999",
    "ssh://host:abc",
    "ssh://bad host",
    "ssh://host:22:33",
    "ssh://[2001:db8::1",
    "ssh://[]",
    "@host.example",
  ]) {
    assert.equal(parseQuickConnect(input), null, `expected null for ${JSON.stringify(input)}`);
  }
});
