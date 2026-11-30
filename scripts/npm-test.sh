#!/usr/bin/env bash
# Tests a packed @earendil-works/djs (scripts/npm-pack.sh's tarball) as a user gets it (D3108):
# installs it into a clean directory and runs, per argument,
#   node | bun | deno   js/pkg-test/smoke.js, which imports the package by name and uses its
#                       API, in that runtime;
#   js-tests            js/test's tests and the sleep-snapshot example on the package (node >= 22.18:
#                       they are TypeScript), on its module; the tests of internal modules
#                       (base, trap, wire, imports, nesting) and of pi's adapter stay out: the
#                       package does not export them;
#   esbuild             main.js bundled by esbuild for node and for browsers, each bundle run by
#                       node from an empty directory: the package bundles with no host setup
#                       (D3930); and core.js, the `/core` entry point, whose bundle must not carry
#                       the module (D3940). esbuild is js/package-lock.json's (scripts/npm-pack.sh
#                       installs it), so this needs no network;
#   bundlers            the same for Bun's bundler (run by bun, and as one executable), rolldown
#                       and Vite (a server-side bundle), and in workerd: Wrangler bundles
#                       js/pkg-test/workerd with the package's `workerd` module (djs.wasm a
#                       module of the bundle, no base64) and `wrangler dev` runs the smoke test
#                       (needs bun; installs rolldown, vite and wrangler, so it needs the network);
#   browser             smoke.js in headless Chromium, the package as native modules (an import
#                       map), bundled by esbuild, Vite and webpack (installs playwright, its
#                       Chromium, vite and webpack, so it needs the network; on Linux, `npx
#                       playwright install-deps chromium` first).
#   scripts/npm-test.sh TARBALL [--dir DIR] [node|bun|deno|js-tests|esbuild|bundlers|browser]...
#   (default: node)
set -euo pipefail
cd "$(dirname "$0")/.."
repo=$PWD
tarball=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
shift
dir=
if [ "${1:-}" = "--dir" ]; then dir=$2; shift 2; fi
[ $# -gt 0 ] || set -- node
if [ -z "$dir" ]; then
  dir=$(mktemp -d)
  trap 'rm -rf "$dir"' EXIT
fi
mkdir -p "$dir"
cd "$dir"
echo '{ "name": "djs-npm-test", "private": true, "type": "module" }' > package.json
npm install --no-audit --no-fund --no-save --prefer-offline --loglevel=error "$tarball"
cp "$repo"/js/pkg-test/*.js "$repo"/js/pkg-test/index.html .
pkg=$dir/node_modules/@earendil-works/djs
# esbuild as js/package-lock.json pins it (installed by scripts/npm-pack.sh, else here).
esbuild=$repo/js/node_modules/.bin/esbuild
need_esbuild() {
  [ -x "$esbuild" ] || (cd "$repo/js" && npm ci --prefer-offline --no-audit --no-fund --loglevel=error)
}

# Runs a bundle where nothing of the package is around: a copy in an empty directory.
#   run_bundle FILE [RUNTIME]     (no runtime: FILE is an executable)
run_bundle() {
  local r rc=0
  r=$(mktemp -d)
  cp "$1" "$r/"
  (cd "$r" && ${2:+"$2"} "./$(basename "$1")") || rc=$?
  rm -rf "$r"
  return $rc
}

for what in "$@"; do
  echo "--- $what"
  case "$what" in
    node) node main.js ;;
    bun) bun main.js ;;
    # No permissions: the package's module is in its code (D3930).
    deno) deno run --no-prompt main.js ;;
    js-tests)
      rm -rf js examples tests && mkdir -p js/test examples tests/corpus
      cp -R "$repo/examples/sleep-snapshot" examples/
      # (determinism.test.ts re-runs the harvest.)
      cp -R "$repo/tests/corpus/codemode-harvest" tests/corpus/
      rm -rf examples/sleep-snapshot/out
      for f in "$repo"/js/test/*.test.ts; do
        # (imports.test.ts and nesting.test.ts test internal helpers beside the Sandbox.)
        case "$(basename "$f")" in
          base.test.ts | trap.test.ts | wire.test.ts | imports.test.ts | nesting.test.ts | pi-vm.test.ts | pi-pool.test.ts) continue ;;
          # (They read internal modules too: the heap layout, the ABI.)
          docs-live.test.ts | huge.test.ts) continue ;;
          # (The harvest corpus is the repository's.)
          snapshot-harvest.test.ts) continue ;;
        esac
        cp "$f" js/test/
      done
      cp "$repo/js/test/pi-setup.ts" "$repo/js/test/docs-module.ts" js/test/
      # The sources' relative imports become the package's entry points.
      node -e '
        const fs = require("fs");
        for (const f of process.argv.slice(1)) {
          const s = fs.readFileSync(f, "utf8")
            .replace(/"(?:\.\.\/)+(?:js\/)?src\/sandbox\.ts"/g, "\"@earendil-works/djs\"");
          const left = /"(?:\.\.\/)+(?:js\/)?src\/[^"]*"/.exec(s);
          if (left) { console.error(`${f}: imports ${left[0]}, which the package does not export`); process.exit(1); }
          fs.writeFileSync(f, s);
        }
      ' js/test/*.ts examples/sleep-snapshot/*.ts
      node --test js/test/*.test.ts
      ;;
    esbuild)
      need_esbuild
      for platform in node browser; do
        "$esbuild" main.js --bundle --platform=$platform --format=esm --log-level=warning --outfile=bundles/esbuild-$platform.mjs
        echo "esbuild ($platform):"
        run_bundle bundles/esbuild-$platform.mjs node
      done
      # The core entry point carries no module (D3940): its bundle stays far below the
      # embedded module's ~650 KB and runs with the module the host passes.
      "$esbuild" core.js --bundle --platform=node --format=esm --log-level=warning --outfile=bundles/esbuild-core.mjs
      size=$(wc -c < bundles/esbuild-core.mjs)
      if [ "$size" -gt 400000 ]; then echo "esbuild (core): the bundle is $size bytes: it carries the module" >&2; exit 1; fi
      echo "esbuild (core, $size bytes):"
      node bundles/esbuild-core.mjs "$pkg/wasm/djs.wasm"
      ;;
    bundlers)
      npm install --no-audit --no-fund --no-save --loglevel=error rolldown@1 vite@8 wrangler@4 "$tarball"
      bun build main.js --target=bun --outfile=bundles/bun.mjs
      echo "bun build:"
      run_bundle bundles/bun.mjs bun
      bun build main.js --compile --outfile=bundles/bun-smoke
      echo "bun build --compile:"
      run_bundle bundles/bun-smoke
      npx rolldown main.js --platform node --format esm --file bundles/rolldown.mjs --log-level warn
      echo "rolldown:"
      run_bundle bundles/rolldown.mjs node
      npx vite build -c vite-ssr.config.js
      echo "vite (ssr):"
      run_bundle bundles/vite-ssr.mjs node
      rm -rf workerd && cp -R "$repo/js/pkg-test/workerd" .
      (cd workerd && WRANGLER_SEND_METRICS=false WRANGLER_LOG=warn npx wrangler deploy --dry-run --outdir dist)
      # The `workerd` module: djs.wasm beside the bundle, not inside it as base64.
      ls workerd/dist/*.wasm > /dev/null
      if grep -q GZIP_BASE64 workerd/dist/worker.js; then echo "npm-test: Wrangler bundled the embedded module" >&2; exit 1; fi
      node workerd-dev.js workerd
      ;;
    browser)
      npm install --no-audit --no-fund --no-save --loglevel=error playwright@1 vite@8 webpack@5 webpack-cli@6 "$tarball"
      npx playwright install chromium # once per playwright version
      node browser.js . index.html
      need_esbuild
      mkdir -p esbuild-dist && cp "$repo/js/pkg-test/esbuild.html" esbuild-dist/index.html
      "$esbuild" page.js --bundle --platform=browser --format=esm --log-level=warning --outfile=esbuild-dist/page.js
      node browser.js esbuild-dist index.html
      mkdir -p vite && cp "$repo/js/pkg-test/vite/index.html" vite/
      npx vite build vite --outDir ../vite-dist --emptyOutDir --logLevel warn
      node browser.js vite-dist index.html
      mkdir -p webpack-dist && cp "$repo/js/pkg-test/webpack.html" webpack-dist/index.html
      npx webpack --mode production --entry ./page.js --output-path webpack-dist --no-stats
      node browser.js webpack-dist index.html
      ;;
    *) echo "npm-test: unknown test $what" >&2; exit 2 ;;
  esac
done
