#!/usr/bin/env bash
# Builds the npm package @earendil-works/djs (js/, D2842, D3105) and packs it:
#   scripts/npm-pack.sh [--module MODULE] [--out DIR]
# 1. the one wasm module djs ships, wasm/djs.wasm: scripts/build-wasm.sh's (release, build-std,
#    as it ships, D3600), or the given file (--module: the gate packs its own
#    build);
# 2. the JavaScript and its declarations: tsc over js/src (js/tsconfig.build.json), with
#    TypeScript from js/package-lock.json (npm ci, once);
# 3. the package directory DIR/package (default target/npm/package): dist/, wasm/, js/README.md,
#    the license files and js/package.json without its scripts and devDependencies, its
#    `imports` naming dist/; dist/module-embedded.js gets the module, gzipped (D3930);
# 4. `npm pack` into DIR. The last line of the output is the tarball's path.
# The package is tested by scripts/npm-test.sh; .github/workflows/publish.yml publishes it.
set -euo pipefail
cd "$(dirname "$0")/.."
out=target/npm
module=
while [ $# -gt 0 ]; do
  case "$1" in
    --module) module=$2; shift 2 ;;
    --out) out=$2; shift 2 ;;
    *) echo "usage: scripts/npm-pack.sh [--module MODULE] [--out DIR]" >&2; exit 2 ;;
  esac
done
mkdir -p "$out"
out=$(cd "$out" && pwd)

if [ -z "$module" ]; then
  scripts/build-wasm.sh >&2
  module=target/wasm32-unknown-unknown/wasm/djs_wasm.wasm
fi

# TypeScript (and esbuild, for scripts/npm-test.sh) as js/package-lock.json pins them;
# installed again only when that changed.
stale=$(node -p '
  const lock = require("./js/package-lock.json").packages;
  Object.keys(lock[""].devDependencies).some((n) => {
    try { return require(`./js/node_modules/${n}/package.json`).version !== lock[`node_modules/${n}`].version; } catch { return true; }
  })')
if [ "$stale" = true ]; then
  (cd js && npm ci --prefer-offline --no-audit --no-fund --loglevel=error) >&2
fi

pkg=$out/package
rm -rf "$pkg"
mkdir -p "$pkg/wasm"
js/node_modules/.bin/tsc -p js/tsconfig.build.json --outDir "$pkg/dist"
# tsc keeps the sources' `./x.ts` specifiers in the declarations; the package has `./x.js`
# (D3105).
node -e '
  const fs = require("fs"), path = require("path");
  const dir = process.argv[1];
  for (const f of fs.readdirSync(dir)) {
    if (!f.endsWith(".d.ts")) continue;
    const p = path.join(dir, f);
    fs.writeFileSync(p, fs.readFileSync(p, "utf8").replace(/(from |import\()"(\.\/[^"]+)\.ts"/g, "$1\"$2.js\""));
  }
' "$pkg/dist"
cp "$module" "$pkg/wasm/djs.wasm"
# The module embedded in dist/module-embedded.js (`#module`'s default, D3930): gzipped, as
# base64, in place of the source's empty string.
node -e '
  const fs = require("fs"), zlib = require("zlib");
  const [file, wasm] = process.argv.slice(1);
  const empty = "const GZIP_BASE64 = \"\";";
  const code = fs.readFileSync(file, "utf8");
  if (code.split(empty).length !== 2) { console.error(`npm-pack: ${file} has no single ${empty}`); process.exit(1); }
  const data = zlib.gzipSync(fs.readFileSync(wasm), { level: 9 }).toString("base64");
  fs.writeFileSync(file, code.replace(empty, () => `const GZIP_BASE64 = "${data}";`));
' "$pkg/dist/module-embedded.js" "$pkg/wasm/djs.wasm"
cp js/README.md LICENSE-MIT LICENSE-APACHE "$pkg/"
# js/package.json without what only the repository needs; `imports` name the built files
# (the repository's name the sources).
node -e '
  const fs = require("fs");
  const p = JSON.parse(fs.readFileSync("js/package.json", "utf8"));
  delete p.scripts;
  delete p.devDependencies;
  const built = (t) => typeof t === "string" ? t.replace(/^\.\/src\/(.*)\.ts$/, "./dist/$1.js") : Object.fromEntries(Object.entries(t).map(([k, v]) => [k, built(v)]));
  p.imports = built(p.imports);
  fs.writeFileSync(process.argv[1], JSON.stringify(p, null, 2) + "\n");
' "$pkg/package.json"

# Every relative specifier of the built code names a file of the package.
node -e '
  const fs = require("fs"), path = require("path");
  const dir = process.argv[1], missing = [];
  for (const f of fs.readdirSync(dir)) {
    if (!/\.(js|d\.ts)$/.test(f)) continue;
    const code = fs.readFileSync(path.join(dir, f), "utf8");
    // Imports, and the assets bundlers copy: `new URL("…", import.meta.url)`.
    const specs = /(?:\bfrom\s*|\bimport\s*\(\s*)"(\.{1,2}\/[^"]+)"|new URL\(\s*"(\.{1,2}\/[^"]+)",\s*import\.meta\.url/g;
    for (const m of code.matchAll(specs)) {
      const spec = m[1] ?? m[2];
      if (!fs.existsSync(path.join(dir, spec))) missing.push(`${f}: ${spec}`);
    }
  }
  // And every target of the package.json `imports`.
  const targets = (t) => typeof t === "string" ? [t] : Object.values(t).flatMap(targets);
  for (const t of targets(JSON.parse(fs.readFileSync(path.join(dir, "../package.json"), "utf8")).imports ?? {})) {
    if (!fs.existsSync(path.join(dir, "..", t))) missing.push(`package.json imports: ${t}`);
  }
  if (missing.length) { console.error("npm-pack: relative specifiers that name no file:\n  " + missing.join("\n  ")); process.exit(1); }
' "$pkg/dist"

(cd "$pkg" && npm pack --pack-destination "$out" --loglevel=warn --json) > "$out/pack.json"
node -e '
  const [r] = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
  const kb = (n) => (n / 1024).toFixed(1).padStart(8) + " KiB";
  for (const f of r.files) console.error(kb(f.size) + "  " + f.path);
  console.error(`${r.entryCount} files, ${kb(r.unpackedSize).trim()} unpacked, ${kb(r.size).trim()} packed`);
  console.log(require("path").join(process.argv[2], r.filename));
' "$out/pack.json" "$out"
