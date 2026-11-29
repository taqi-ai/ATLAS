// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
// Checks every dependency's licence against an allow list and writes
// THIRD_PARTY_NOTICES.md. Run from the project root after `. .\env.ps1`:
//   node scripts/licenses.mjs            check and write
//   node scripts/licenses.mjs --check    check only
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

// Permissive licences, plus MPL-2.0 for libraries used unmodified.
const ALLOWED = new Set([
  "MIT", "MIT-0", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause",
  "ISC", "Zlib", "0BSD", "Unicode-3.0", "Unicode-DFS-2016", "CC0-1.0", "BSL-1.0", "Unlicense",
  "CDLA-Permissive-2.0", "MPL-2.0", "BlueOak-1.0.0",
]);

/** Evaluate an SPDX expression: OR needs one allowed side, AND needs both. */
export function allowed(expression) {
  const text = expression.replace(/\//g, " OR ");
  const tokens = text.match(/\(|\)|[A-Za-z0-9.+-]+/g) ?? [];
  let i = 0;
  const atom = () => {
    if (tokens[i] === "(") {
      i++;
      const v = either();
      i++;
      return v;
    }
    let id = tokens[i++];
    if (tokens[i] === "WITH") {
      id += ` WITH ${tokens[i + 1]}`;
      i += 2;
    }
    return ALLOWED.has(id);
  };
  const both = () => {
    let v = atom();
    while (tokens[i] === "AND") {
      i++;
      const w = atom();
      v = v && w;
    }
    return v;
  };
  const either = () => {
    let v = both();
    while (tokens[i] === "OR") {
      i++;
      const w = both();
      v = v || w;
    }
    return v;
  };
  return tokens.length > 0 && either();
}

function licenceTexts(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((f) => /^(licen[cs]e|copying|notice|unlicense|copyright)/i.test(f))
    .map((f) => join(dir, f))
    .filter((f) => statSync(f).isFile())
    .sort()
    .map((f) => readFileSync(f, "utf8").replace(/\r\n/g, "\n").trim());
}

function rustPackages() {
  const meta = JSON.parse(
    execFileSync(
      "cargo",
      ["metadata", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc", "--locked"],
      { cwd: root, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 },
    ),
  );
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const packages = new Map(meta.packages.map((p) => [p.id, p]));
  // Everything linked into or run to build the program. Test-only crates are
  // left out.
  const seen = new Set();
  const queue = [...meta.workspace_members];
  while (queue.length) {
    const id = queue.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    for (const d of nodes.get(id).deps) {
      if (d.dep_kinds.some((k) => k.kind !== "dev")) queue.push(d.pkg);
    }
  }
  return [...seen]
    .filter((id) => !meta.workspace_members.includes(id))
    .map((id) => {
      const p = packages.get(id);
      return {
        name: p.name,
        version: p.version,
        licence: p.license ?? "",
        source: p.repository ?? "",
        dir: dirname(p.manifest_path),
        shipped: true,
      };
    });
}

function npmPackages() {
  const app = join(root, "app");
  const lock = JSON.parse(readFileSync(join(app, "package-lock.json"), "utf8"));
  // Svelte's runtime is compiled into the interface although it is listed as a
  // development dependency.
  const bundled = new Set(["svelte", "clsx", "esm-env"]);
  return Object.entries(lock.packages)
    .filter(([path]) => path.startsWith("node_modules/"))
    .map(([path, p]) => {
      const name = path.slice(path.lastIndexOf("node_modules/") + 13);
      const dir = join(app, path);
      let own = {};
      if (existsSync(join(dir, "package.json"))) own = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
      return {
        name,
        version: p.version,
        licence: p.license ?? own.license ?? "",
        source: own.repository?.url ?? own.homepage ?? "",
        dir,
        shipped: !p.dev || bundled.has(name),
      };
    });
}

const rust = rustPackages();
const npm = npmPackages();
const bad = [...rust, ...npm].filter((p) => !allowed(p.licence));
if (bad.length) {
  console.error("Licences that are not on the allow list:");
  for (const p of bad) console.error(`  ${p.name} ${p.version}: ${p.licence || "none declared"}`);
  process.exit(1);
}
const weak = [...rust, ...npm].filter((p) => /MPL/.test(p.licence) && !/ OR /.test(p.licence));
console.log(`${rust.length} Rust and ${npm.length} npm packages checked. All allowed.`);
if (weak.length) console.log(`MPL-2.0 (unmodified): ${weak.map((p) => p.name).join(", ")}`);

if (!process.argv.includes("--check")) {
  const shipped = [...rust, ...npm.filter((p) => p.shipped)].sort(
    (a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version),
  );
  // Identical licence texts are printed once, with the packages that use them.
  const texts = new Map();
  for (const p of shipped) {
    for (const t of licenceTexts(p.dir)) {
      const users = texts.get(t) ?? [];
      users.push(`${p.name} ${p.version}`);
      texts.set(t, users);
    }
  }
  const lines = [
    "# Third-party notices",
    "",
    "ATLAS includes or is built with the open-source software below. Generated by `scripts/licenses.mjs`.",
    "",
    "SQLite, included through libsqlite3-sys, is in the public domain.",
    "The optional model runtime (llama.cpp, MIT) and models are not distributed with this program. The app downloads them from their publishers when you ask, and shows each licence.",
    "",
    "Source code for MPL-2.0 packages is available at the addresses listed.",
    "",
    "## Packages",
    "",
    "| Package | Version | Licence | Source |",
    "|---|---|---|---|",
    ...shipped.map((p) => `| ${p.name} | ${p.version} | ${p.licence} | ${p.source.replace(/^git\+/, "")} |`),
    "",
    "## Licence texts",
    "",
  ];
  for (const [text, users] of [...texts].sort((a, b) => a[1][0].localeCompare(b[1][0]))) {
    lines.push(`### ${users.join(", ")}`, "", "````text", text, "````", "");
  }
  writeFileSync(join(root, "THIRD_PARTY_NOTICES.md"), lines.join("\n"));
  const without = shipped.filter((p) => !licenceTexts(p.dir).length);
  console.log(`Notices written for ${shipped.length} packages.`);
  if (without.length) console.log(`${without.length} ship no licence file; their declared licence and source are listed.`);
}
