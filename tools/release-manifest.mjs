#!/usr/bin/env node
// Generate latest.json (the auto-update feed) from a directory of release
// artifacts. Used by the GitHub release workflow and the local pipeline.
//
// Usage:
//   node tools/release-manifest.mjs <dist-dir> --version 0.2.0 --tag v0.2.0 \
//        --repo lucky95270/ai-crt [--base-url URL] [--output path]
//
// The manifest is consumed by `ai-crt update check`, `GET /api/v1/update` and
// the web update banner.

import { createHash } from "node:crypto";
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";
import process from "node:process";

function parseArgs(argv) {
  const [distDir, ...rest] = argv;
  const options = { distDir };
  for (let index = 0; index < rest.length; index += 1) {
    const key = rest[index];
    const value = rest[index + 1];
    if (!key.startsWith("--")) {
      throw new Error(`unexpected argument: ${key}`);
    }
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`missing value for ${key}`);
    }
    options[key.slice(2)] = value;
    index += 1;
  }
  return options;
}

const SKIP_NAMES = new Set(["SHA256SUMS", "latest.json", "release-manifest.json"]);

function isChecksumFile(name) {
  return (
    name.startsWith("SHA256SUMS") ||
    name.endsWith(".sig") ||
    name.endsWith(".pem") ||
    name.endsWith(".sigstore") ||
    name.endsWith(".sha256")
  );
}

function normalizeArch(arch) {
  switch (arch) {
    case "amd64":
    case "x64":
    case "x86_64":
      return "x86_64";
    case "arm64":
    case "aarch64":
      return "aarch64";
    case "arm":
    case "armv7":
    case "armv7l":
      return "arm";
    case "386":
    case "i386":
    case "i686":
    case "x86":
      return "x86";
    default:
      return arch;
  }
}

export function inferAsset(name) {
  if (name === "sbom.spdx.json" || name === "sbom.cdx.json") {
    return { platform: "any", arch: "any", kind: "sbom" };
  }
  let match = /^ai-crt-(\d+\.\d+\.\d+)\.tgz$/.exec(name);
  if (match) {
    return { platform: "kubernetes", arch: "universal", kind: "helm" };
  }
  match = /^ai-crt_[^_]+_(linux)_(amd64|arm64|x86_64|aarch64)\.docker\.tar\.gz$/.exec(name);
  if (match) {
    return { platform: "container", arch: normalizeArch(match[2]), kind: "docker-archive" };
  }
  match = /^ai-crt_[^_]+_(ios|android|harmony)_(unsigned|universal)\.xcarchive\.zip$/.exec(name);
  if (match) {
    return {
      platform: match[1] === "harmony" ? "harmonyos" : match[1],
      arch: "universal",
      kind: "xcarchive",
    };
  }
  match = /^ai-crt_[^_]+_(linux|windows)_(x86_64|aarch64|arm64|armv7|x86)\.(tar\.gz|zip|deb|rpm)$/.exec(
    name,
  );
  if (match) {
    return { platform: match[1], arch: normalizeArch(match[2]), kind: match[3] };
  }
  match = /^ai-crt_[^_]+_(macos)_(universal)\.(tar\.gz|zip|dmg)$/.exec(name);
  if (match) {
    return { platform: match[1], arch: "universal", kind: match[3] };
  }
  match = /^ai-crt_[^_]+_(web|harmony)_(pwa)\.(tar\.gz|zip)$/.exec(name);
  if (match) {
    return {
      platform: match[1] === "harmony" ? "harmonyos" : "web",
      arch: "universal",
      kind: "pwa",
    };
  }
  match = /^ai-crt_[^_]+_(android|ios|harmony|web)_(universal)(_debug)?\.(apk|aab|ipa|tar\.gz|zip)$/.exec(
    name,
  );
  if (match) {
    return {
      platform: match[1] === "harmony" ? "harmonyos" : match[1],
      arch: "universal",
      kind: match[4],
    };
  }
  match = /^ai-crt_[^_]+_([a-z0-9]+)_([a-z0-9_]+)\.(apk|aab|ipa|tar\.gz|zip|deb|rpm)$/.exec(name);
  if (match) {
    return {
      platform: match[1] === "harmony" ? "harmonyos" : match[1],
      arch: normalizeArch(match[2]),
      kind: match[3],
    };
  }
  const extension = path.extname(name).replace(/^\./, "") || "file";
  return { platform: "any", arch: "any", kind: extension };
}

function sha256(filePath) {
  return createHash("sha256").update(readFileSync(filePath)).digest("hex");
}

const options = parseArgs(process.argv.slice(2));
const { distDir } = options;
if (!distDir || !options.version || !options.tag || !options.repo) {
  console.error(
    "usage: release-manifest.mjs <dist-dir> --version <ver> --tag <tag> --repo <owner/repo> [--base-url URL] [--output path]",
  );
  process.exit(2);
}
const baseUrl =
  options["base-url"] || `https://github.com/${options.repo}/releases/download/${options.tag}`;
const outputPath = options.output || path.join(distDir, "latest.json");

const entries = readdirSync(distDir).sort();
const assets = [];
for (const name of entries) {
  if (SKIP_NAMES.has(name) || isChecksumFile(name)) {
    continue;
  }
  const filePath = path.join(distDir, name);
  const stats = statSync(filePath);
  if (!stats.isFile()) {
    continue;
  }
  const inferred = inferAsset(name);
  assets.push({
    name,
    platform: inferred.platform,
    arch: inferred.arch,
    kind: inferred.kind,
    url: `${baseUrl.replace(/\/$/, "")}/${encodeURIComponent(name)}`,
    sha256: sha256(filePath),
    size: stats.size,
  });
}

const manifest = {
  schema: 1,
  product: "ai-crt",
  version: options.version,
  tag: options.tag,
  published_at: options["published-at"] || new Date().toISOString(),
  release_url: `https://github.com/${options.repo}/releases/tag/${options.tag}`,
  assets,
};
writeFileSync(outputPath, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
console.log(`release-manifest: wrote ${outputPath} with ${assets.length} assets`);
