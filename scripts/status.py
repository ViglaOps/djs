#!/usr/bin/env python3
"""Records measured status numbers in tests/scores/status.tsv (D2101).

README.md and the guide show them through `djs-docs` generated regions (`gen:status`),
which only read the file: numbers that need a build, a benchmark or another repository
are measured here, on request, and checked in with the commit they were measured at.
Counts that follow from the repository (test262 groups, ratchets, corpus cases, the base
image) are computed by djs-docs itself and need no recording.

usage:
  scripts/status.py size              build the shipped module and record its sizes: bytes,
                                      gzip -9, brotli -q 11, code and data and its coded base
                                      section
  scripts/status.py speed [-n N]      scripts/perf/wmeasure.py on the README workloads:
                                      instructions of djs-wasm and quickjs-wasi (needs
                                      scripts/perf/setup.sh; takes minutes)
  scripts/status.py startup           js/bench/sandbox.bench.ts: vm_new, Sandbox.create, the
                                      first run, a 10,000-fuel slice (median of 3 runs)
  scripts/status.py bounds            what the arena's bounds checks would cost: the shipped
                                      module (unchecked, `unsafe-heap`) against the same build
                                      with the checks, gzip -9 bytes and instructions on the
                                      speed workloads (takes minutes)
  scripts/status.py heap              heap bytes per object (scripts/size/object-bytes.ts) and
                                      wasm memory: a fresh sandbox, ten million appends, a
                                      10 MiB string parameter
  scripts/status.py bench             copy what the guide quotes from the latest run in
                                      tests/scores/bench.tsv (scripts/bench.sh --record)
  scripts/status.py engines           the benchmarks page's engine comparison: scripts/bench-engines.sh
                                      (fetches and builds the engines into vendor/engines) three
                                      times over the codemode workload set; per engine module
                                      sizes, compile time, idle memory and startup, per workload
                                      run time and memory (medians of the 3 runs)
  scripts/status.py engines --engines a,b
                                      the same for these engines only (run.ts names or keys):
                                      their keys, their load as engines/<engine>/load, no ops
                                      and bridge for the others; to add an engine without
                                      re-recording the rest
  scripts/status.py ops               js/bench/engines/ops.ts three times (djs and the two QuickJS
                                      releases): per operation djs's time and the best QuickJS
                                      build's (medians); `engines` runs it too
  scripts/status.py bridge            js/bench/engines/bridge.ts three times: per payload and engine
                                      the time and memory of passing it in and out, per end-to-end
                                      case the run time (medians); `engines` runs it too;
                                      --engines a,b as for `engines`
  scripts/status.py traps [--engines a,b]
                                      js/bench/engines/traps.ts once: per engine and runaway
                                      case its outcome, error, cause, time, memory and whether
                                      a fresh VM still runs (outcomes, not timings: one run)
  scripts/status.py tarballs          the npm tarball (with its dependencies) of every engine of
                                      the benchmarks page that ships through npm, from npm's
                                      cache by package-lock.json's integrity hashes, and its
                                      unpacked size; djs's from scripts/npm-pack.sh
  scripts/status.py all               size, speed, startup, bounds, heap, engines, bench
  scripts/status.py set [--at WHEN] KEY VALUE...
                                      record values measured elsewhere, for example
                                      `set speed/x/djs-wasm 1.0`; --at names an older
                                      measurement (an issue or commit) instead of HEAD
"""
import datetime
import gzip
import os
import re
import shutil
import subprocess
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
FILE = os.path.join(ROOT, "tests/scores/status.tsv")
WASM = os.path.join(ROOT, "target/wasm32-unknown-unknown/wasm/djs_wasm.wasm")
HEADER = [
    "# Measured status numbers (D2101): `scripts/status.py` writes this file, and the",
    "# `gen:status` regions of README.md and docs/guide read it. Do not edit by hand.",
    "key\tvalue\tcommit\tdate",
]
# The workloads of the speed table (`gen:status speed`) (scripts/perf/w/), in table order.
SPEED = ["tight", "prop1", "strings", "arrays", "json", "json-date", "forof", "calls",
         "push-pop", "pi-like", "foreach", "higher-order"]


def load():
    rows = {}
    if os.path.exists(FILE):
        for line in open(FILE, encoding="utf-8"):
            line = line.rstrip("\n")
            if not line or line.startswith("#") or line.startswith("key\t"):
                continue
            k, v, c, d = line.split("\t")
            rows[k] = (v, c, d)
    return rows


def save(rows, new, at=None):
    commit = at or subprocess.run(["git", "rev-parse", "--short=10", "HEAD"], cwd=ROOT,
                            capture_output=True, text=True, check=True).stdout.strip()
    dirty = subprocess.run(["git", "status", "--porcelain", "--untracked-files=no"], cwd=ROOT,
                           capture_output=True, text=True, check=True).stdout.strip()
    if dirty and not at:
        commit += "-dirty"
    date = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d")
    for k, v in new.items():
        rows[k] = (str(v), commit, date)
        print(f"{k}\t{v}")
    with open(FILE, "w", encoding="utf-8") as f:
        f.write("\n".join(HEADER) + "\n")
        for k in sorted(rows):
            f.write("\t".join([k, *rows[k]]) + "\n")


def leb(b, i):
    r = shift = 0
    while True:
        x = b[i]
        i += 1
        r |= (x & 0x7F) << shift
        shift += 7
        if x < 0x80:
            return r, i


def section_sizes(b):
    """Payload bytes of the code (10) and data (11) sections."""
    out = {}
    i = 8
    while i < len(b):
        sid = b[i]
        n, j = leb(b, i + 1)
        out[sid] = out.get(sid, 0) + n
        i = j + n
    return out.get(10, 0), out.get(11, 0)


# The base image of a module: decoded (an instance's `djs_base_len`) and coded (the
# `djs_base` custom section), and the operations of its one export (D3320), as `decoded coded
# ops`.
BASE_JS = """
import fs from "node:fs";
import { djsExports } from "./js/src/abi.ts";
const m = new WebAssembly.Module(fs.readFileSync(process.argv[1]));
const x = djsExports(m);
x.djs_base_ptr();
const ops = Object.values(x).filter((f) => typeof f === "function").length;
console.log(x.djs_base_len(), WebAssembly.Module.customSections(m, "djs_base")[0].byteLength, ops);
"""


def base(path):
    out = subprocess.run(["node", "--input-type=module", "-e", BASE_JS, path], capture_output=True, text=True,
                         check=True, cwd=ROOT)
    decoded, coded, ops = out.stdout.split()
    return int(decoded), int(coded), int(ops)


def build(*flags):
    subprocess.run(["nice", "-n", "10", os.path.join(ROOT, "scripts/build-wasm.sh"), *flags], check=True)


def size(rows):
    build()
    b = open(WASM, "rb").read()
    code, data = section_sizes(b)
    _, coded, ops = base(WASM)
    new = {
        "wasm/bytes": len(b),
        "wasm/gzip": len(gzip.compress(b, compresslevel=9, mtime=0)),
        "wasm/code": code,
        "wasm/data": data,
        "wasm/base-coded": coded,
        "wasm/ops": ops,
    }
    if shutil.which("brotli"):
        r = subprocess.run(["brotli", "-c", "-q", "11"], input=b, capture_output=True, check=True)
        new["wasm/brotli"] = len(r.stdout)
    return new


def speed(n):
    out = subprocess.run(
        ["python3", os.path.join(ROOT, "scripts/perf/wmeasure.py"), "-n", str(n), "--wasm", WASM, *SPEED],
        cwd=ROOT, capture_output=True, text=True, check=True).stdout
    new = {}
    for line in out.splitlines():
        m = re.match(r"(\S+)\s+(djs-wasm|qjs-wasi)\s+([\d.]+)\s", line)
        if m:
            new[f"speed/{m.group(1)}/{m.group(2)}"] = m.group(3)
    missing = [w for w in SPEED if f"speed/{w}/djs-wasm" not in new or f"speed/{w}/qjs-wasi" not in new]
    if missing:
        sys.exit(f"status.py: wmeasure gave no numbers for {', '.join(missing)}:\n{out}")
    return new


def node(*args, env=None, check=True):
    r = subprocess.run(["node", *args], cwd=ROOT, capture_output=True, text=True,
                       env=dict(os.environ, **(env or {})))
    if check and r.returncode != 0:
        sys.exit(f"status.py: node {' '.join(args)} failed:\n{r.stdout[-3000:]}\n{r.stderr[-3000:]}")
    return r.stdout


def median(xs):
    xs = sorted(xs)
    return xs[len(xs) // 2]


def startup():
    pats = {"startup/vm-new-us": r"^vm_new: ([\d.]+) us", "startup/sandbox-us": r"^Sandbox.create: ([\d.]+) us",
            "startup/sandbox-run-us": r"^Sandbox.create \+ first run: ([\d.]+) us",
            "startup/instantiate-us": r"^instantiate: ([\d.]+) us",
            # One 10,000-fuel slice of a tight loop (a host's poll interval).
            "fuel/slice-us": r"^fuel slice: ([\d.]+) us"}
    runs = {k: [] for k in pats}
    for _ in range(3):
        out = node("js/bench/sandbox.bench.ts", env={"DJS_WASM": WASM})
        for k, p in pats.items():
            m = re.search(p, out, re.M)
            if not m:
                sys.exit(f"status.py: no {k} in sandbox.bench.ts's output:\n{out}")
            runs[k].append(float(m.group(1)))
    return {k: median(xs) for k, xs in runs.items()}


def bounds():
    # The shipped module reads the arena unchecked (D3100); this builds it with the checks
    # (no `unsafe-heap`) to say what they would cost.
    target = os.path.join(ROOT, "target/checked-wasm")
    subprocess.run(["nice", "-n", "10", os.path.join(ROOT, "scripts/with-wasm-env.sh"), "cargo", "build",
                    "-p", "djs-wasm", "--target", "wasm32-unknown-unknown", "--profile", "wasm", "--quiet",
                    "--features", "snapshot,cold-unicode"],
                   cwd=ROOT, env=dict(os.environ, CARGO_TARGET_DIR=target), check=True)
    checked = os.path.join(target, "wasm32-unknown-unknown/wasm/djs_wasm.wasm")
    gz = lambda p: len(gzip.compress(open(p, "rb").read(), compresslevel=9, mtime=0))
    out = subprocess.run(
        ["python3", os.path.join(ROOT, "scripts/perf/wmeasure.py"), "-n", "3", "--noqjs",
         "--wasm", checked, "--wasm", WASM, *SPEED],
        cwd=ROOT, capture_output=True, text=True, check=True).stdout
    # One line per workload and build, in --wasm order: `name  djs0  Minstr ...`.
    ins = {}
    for line in out.splitlines():
        m = re.match(r"(\S+)\s+djs[01]\s+([\d.]+)\s", line)
        if m:
            ins.setdefault(m.group(1), []).append(float(m.group(2)))
    pct = {w: 100 * (v[0] / v[1] - 1) for w, v in ins.items() if len(v) == 2}
    if len(pct) != len(SPEED):
        sys.exit(f"status.py: wmeasure gave no pair of numbers for every workload:\n{out}")
    return {
        "bounds/gzip": gz(checked) - gz(WASM),
        "bounds/instructions-max-pct": round(max(pct.values()), 1),
        "bounds/instructions-median-pct": round(median(list(pct.values())), 1),
    }


# wasm memory (bytes) of a fresh sandbox; after ten million one-character appends; after a
# 10 MiB ASCII string came in as a parameter (straight into the arena) and one with a
# single non-ASCII character (through the staging buffer).
HEAP_JS = """
import { readFileSync } from "node:fs";
import { Sandbox } from "./js/src/sandbox.ts";
const module = await WebAssembly.compile(readFileSync(process.argv[1]));
const memory = (sb) => sb.x.memory.buffer.byteLength;
const fresh = new Sandbox({ module });
const out = [memory(fresh)];
const append = new Sandbox({ module, memoryLimit: 2 ** 31 });
append.run("function f() { let s = ''; for (let i = 0; i < 1e7; i++) s += 'x'; return s.length; } return f();");
out.push(memory(append));
for (const s of ["x".repeat(10 << 20), "\u00e9" + "x".repeat((10 << 20) - 1)]) {
  const sb = new Sandbox({ module, memoryLimit: 2 ** 31 });
  sb.run("return s.length", { s });
  out.push(memory(sb));
}
console.log(out.join(" "));
"""


def heap():
    new = {}
    out = node("scripts/size/object-bytes.ts", WASM)
    for line in out.splitlines():
        name, v = line.split("\t")
        new[f"heap/{name}"] = float(v)
    fresh, append, ascii, staged = (int(x) for x in node("--input-type=module", "-e", HEAP_JS, WASM).split())
    new["heap/sandbox-memory"] = fresh
    new["heap/append-10m-memory"] = append
    new["heap/string-10mib-memory"] = ascii
    new["heap/string-10mib-staged-memory"] = staged
    return new


# What the guide quotes from tests/scores/bench.tsv. Ratios of two benchmarks of one run:
# status key -> (numerator, denominator); the time of the first over that of the second, or
# for throughputs (MB/s) the second's over the first's.
BENCH = {
    "wire/decode-vs-json-objects": ("wasm/parse_json 10k-objects", "wasm/decode 10k-objects"),
    "wire/decode-vs-json-string": ("wasm/parse_json 1mib-string", "wasm/decode 1mib-string"),
    "wire/read-vs-json-objects": ("wasm/json_stringify 10k-objects", "wasm/readValue 10k-objects"),
    "wire/read-vs-json-text": ("wasm/json_stringify 1mib-text-unicode", "wasm/readValue 1mib-text-unicode"),
}
# (`native/foreach-x` and `native/arrays-x`, generated Rust against the same builtin as
# bytecode, stay as recorded at 35ed5ab789: the bench lost its bytecode twin in 0251.)


def bench():
    """[(values, commit)]: the latest run of each quoted benchmark pair, by commit."""
    latest = {}
    for line in open(os.path.join(ROOT, "tests/scores/bench.tsv"), encoding="utf-8"):
        f = line.rstrip("\n").split("\t")
        if len(f) == 6 and f[0] != "date":
            latest[f[3]] = (float(f[4]), f[5], f[1])
    groups = {}
    for k, (a, b) in BENCH.items():
        if a not in latest or b not in latest:
            sys.exit(f"status.py: no {a} or {b} in tests/scores/bench.tsv (scripts/bench.sh --record)")
        (va, unit, ca), (vb, _, cb) = latest[a], latest[b]
        if ca != cb:
            sys.exit(f"status.py: {a} and {b} come from different runs ({ca}, {cb}): record them together")
        ratio = vb / va if unit == "MB/s" else va / vb
        groups.setdefault(ca, {})[k] = round(100 * ratio) if k.endswith("-pct") else round(ratio, 2)
    return list(groups.items())


def engines(only=None):
    """`engines/...` keys from three runs of js/bench/engines/run.ts (medians); `only`: a
    comma-separated list of engines, whose load goes to `engines/<engine>/load`."""
    import json
    subprocess.run([os.path.join(ROOT, "scripts/bench-engines.sh"), "--setup"], cwd=ROOT, check=True)
    out = os.path.join(ROOT, "work/scratch/status-engines")
    os.makedirs(out, exist_ok=True)
    runs = []
    for i in range(3):
        f = os.path.join(out, f"run{i}.json")
        sel = ["--engines", only] if only else []
        r = subprocess.run(["node", "js/bench/engines/run.ts", "--json", f, *sel], cwd=ROOT, capture_output=True, text=True)
        # Exit 1: an engine's result differs from node's: a broken comparison, not a number.
        if r.returncode != 0:
            sys.exit(f"status.py: js/bench/engines/run.ts failed:\n{r.stdout[-3000:]}\n{r.stderr[-3000:]}")
        print(r.stdout.splitlines()[0])
        runs.append(json.load(open(f)))
    vals = {}

    def put(k, v):
        # None: a number the engine has not (psychoscript's linear memory).
        if v is not None:
            vals.setdefault(k, []).append(v)
    slug = lambda name: re.sub(r"-$", "", re.sub(r"[^a-z0-9]+", "-", name.lower()))
    for run in runs:
        if not only:
            put("engines/load", run["load"][0])
        for e in run["engines"]:
            k = f"engines/{slug(e['name'])}"
            if only:
                put(f"{k}/load", run["load"][0])
            for part in ("wasm", "glue"):
                for m in ("bytes", "gzip", "brotli"):
                    put(f"{k}/{part}-{m}", e[part][m])
            put(f"{k}/compile-ms", e["compileMs"])
            put(f"{k}/idle-memory", e["idleMemory"])
            put(f"{k}/startup-ms", e["startupMs"])
            for w, x in e["workloads"].items():
                put(f"{k}/{w}/run-ms", x["runMs"])
                put(f"{k}/{w}/memory", x["memory"])
                # The V8 heap engine (psychoscript): everything the run allocated too.
                put(f"{k}/{w}/allocated", x.get("allocated"))
    new = {}
    for k, xs in vals.items():
        v = median(xs)
        new[k] = round(v, 1) if k.endswith("/load") else round(v, 3) if k.endswith("-ms") else int(v)
    if not only:
        new.update(ops())
    new.update(bridge(only))
    return new


def ops_slug(name):
    """An op's key in status.tsv: `regex replace /\\s+/g x20` -> `regex-replace-s-g-x20`."""
    return re.sub(r"-+", "-", re.sub(r"[^a-z0-9]+", "-", name.lower())).strip("-")


def ops():
    """`engines/ops/<op>/{djs,quickjs}` (ms, medians of three runs; quickjs: the faster of
    the two QuickJS releases in each run) and `engines/ops/load`."""
    import json
    f = os.path.join(ROOT, "work/scratch/status-engines/ops.json")
    os.makedirs(os.path.dirname(f), exist_ok=True)
    vals = {}
    for _ in range(3):
        r = subprocess.run(["node", "js/bench/engines/ops.ts", "--json", f], cwd=ROOT, capture_output=True, text=True)
        if r.returncode != 0:
            sys.exit(f"status.py: js/bench/engines/ops.ts failed:\n{r.stdout[-3000:]}\n{r.stderr[-3000:]}")
        run = json.load(open(f))
        if len({ops_slug(n) for n in run["ops"]}) != len(run["ops"]):
            sys.exit("status.py: two ops of js/bench/engines/ops.ts have the same key")
        vals.setdefault("engines/ops/load", []).append(run["load"])
        for name, row in run["ops"].items():
            k = f"engines/ops/{ops_slug(name)}"
            vals.setdefault(f"{k}/djs", []).append(row[0])
            vals.setdefault(f"{k}/quickjs", []).append(min(row[1:]))
    return {k: round(median(xs), 1 if k.endswith("load") else 3) for k, xs in vals.items()}


def bridge(only=None):
    """`engines/bridge/...` keys from three runs of js/bench/engines/bridge.ts (medians):
    per engine and payload `in-ms`, `out-ms`, `in-memory`, `out-memory` (each its best
    path's), per case `e2e/<case>-ms`, the payloads' sizes and the load (with `only`, a
    comma-separated list of engines: their keys, the load as `engines/bridge/<engine>/load`)."""
    import json
    f = os.path.join(ROOT, "work/scratch/status-engines/bridge.json")
    os.makedirs(os.path.dirname(f), exist_ok=True)
    vals = {}

    def put(k, v):
        if v is not None:
            vals.setdefault(k, []).append(v)
    slug = lambda name: re.sub(r"-$", "", re.sub(r"[^a-z0-9]+", "-", name.lower()))
    for _ in range(3):
        sel = ["--engines", only] if only else []
        r = subprocess.run(["node", "js/bench/engines/bridge.ts", "--json", f, *sel], cwd=ROOT, capture_output=True, text=True)
        # Exit 1: a value read back differs, or a case's result: a broken comparison.
        if r.returncode != 0:
            sys.exit(f"status.py: js/bench/engines/bridge.ts failed:\n{r.stdout[-3000:]}\n{r.stderr[-3000:]}")
        run = json.load(open(f))
        if not only:
            put("engines/bridge/load", run["load"])
            for p in run["payloads"]:
                put(f"engines/bridge/payload/{p['name']}/bytes", p["bytes"])
        for e in run["engines"]:
            k = f"engines/bridge/{slug(e['name'])}"
            if only:
                put(f"{k}/load", run["load"])
            put(f"{k}/idle-memory", e["idleMemory"])
            for p, cells in e["payloads"].items():
                if cells is None:
                    continue
                for d in ("in", "out"):
                    put(f"{k}/{p}/{d}-ms", cells[d]["ms"])
                    put(f"{k}/{p}/{d}-memory", cells[d]["memory"])
            for c, cell in e["e2e"].items():
                put(f"{k}/e2e/{c}-ms", cell["ms"])
    new = {}
    for k, xs in vals.items():
        v = median(xs)
        new[k] = round(v, 1) if k.endswith("load") else round(v, 4) if k.endswith("-ms") else int(v)
    return new


def traps(only=None):
    """`traps/<engine>/<case>/{outcome,error,cause,ms,memory,rss,fresh}` from one run of
    js/bench/engines/traps.ts, and `traps/load` (with `only`: `traps/<engine>/load`)."""
    import json
    f = os.path.join(ROOT, "work/scratch/status-engines/traps.json")
    os.makedirs(os.path.dirname(f), exist_ok=True)
    sel = ["--engines", only] if only else []
    r = subprocess.run(["node", "js/bench/engines/traps.ts", "--json", f, *sel], cwd=ROOT, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"status.py: js/bench/engines/traps.ts failed:\n{r.stdout[-3000:]}\n{r.stderr[-3000:]}")
    print(r.stdout)
    run = json.load(open(f))
    slug = lambda name: re.sub(r"-$", "", re.sub(r"[^a-z0-9]+", "-", name.lower()))
    new = {} if only else {"traps/load": round(run["load"], 1)}
    for e in run["engines"]:
        k = f"traps/{slug(e['name'])}"
        if only:
            new[f"{k}/load"] = round(run["load"], 1)
        for c, x in e["cases"].items():
            for m in ("outcome", "error", "cause"):
                new[f"{k}/{c}/{m}"] = x[m] or "-"
            new[f"{k}/{c}/ms"] = round(x["ms"], 1)
            for m in ("memory", "heap", "rss"):
                if x[m] is not None:
                    new[f"{k}/{c}/{m}"] = int(x[m])
            new[f"{k}/{c}/fresh"] = 1 if x["fresh"] else 0
    return new


# The npm packages each engine of the benchmarks page installs (with their dependencies in
# js/bench/engines/package-lock.json; optional ones, monty's native builds, left out).
TARBALLS = {
    "quickjs-wasi": ["quickjs-wasi"],
    "quickjs-emscripten": ["quickjs-emscripten-core", "@jitl/quickjs-wasmfile-release-sync"],
    "quickjs-emscripten-ng": ["quickjs-emscripten-core", "@jitl/quickjs-ng-wasmfile-release-sync"],
    "monty": ["@pydantic/monty"],
    "psychoscript": ["psychoscript"],
}


def tarballs():
    """`engines/<engine>/tarball-bytes` and `tarball-unpacked` for every npm engine and djs,
    and `engines/monty/native-tarball-bytes`: the native package npm also fetches for
    this platform, which the wasm build does not need."""
    import base64
    import json
    subprocess.run([os.path.join(ROOT, "scripts/bench-engines.sh"), "--setup"], cwd=ROOT, check=True)
    common = subprocess.run(["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], cwd=ROOT,
                            capture_output=True, text=True, check=True).stdout.strip()
    npm = os.path.join(os.environ.get("DJS_ENGINES", os.path.join(os.path.dirname(common), "vendor/engines")), "npm")
    lock = json.load(open(os.path.join(ROOT, "js/bench/engines/package-lock.json")))["packages"]
    cache = subprocess.run(["npm", "config", "get", "cache"], capture_output=True, text=True, check=True).stdout.strip()

    def tarball(name):
        entry = lock[f"node_modules/{name}"]
        alg, b64 = entry["integrity"].split("-", 1)
        h = base64.b64decode(b64).hex()
        f = os.path.join(cache, "_cacache/content-v2", alg, h[:2], h[2:4], h[4:])
        if not os.path.exists(f):
            subprocess.run(["npm", "cache", "add", f"{name}@{entry['version']}"], check=True, capture_output=True)
        return os.path.getsize(f)

    def unpacked(d):
        return sum(os.path.getsize(os.path.join(r, f)) for r, _, fs in os.walk(d) for f in fs)

    def closure(names):
        seen = []
        todo = list(names)
        while todo:
            n = todo.pop()
            if n not in seen:
                seen.append(n)
                todo += list(lock[f"node_modules/{n}"].get("dependencies", {}))
        return seen
    new = {}
    for e, names in TARBALLS.items():
        pkgs = closure(names)
        new[f"engines/{e}/tarball-bytes"] = sum(tarball(n) for n in pkgs)
        new[f"engines/{e}/tarball-unpacked"] = sum(unpacked(os.path.join(npm, "node_modules", n)) for n in pkgs)
        print(f"{e}: {', '.join(pkgs)}", file=sys.stderr)
    native = [k[len("node_modules/"):] for k, v in lock.items()
              if k.startswith("node_modules/@pydantic/monty-") and os.path.isdir(os.path.join(npm, k))]
    if native:
        new["engines/monty/native-tarball-bytes"] = sum(tarball(n) for n in native)
    out = os.path.join(ROOT, "work/scratch/status-engines/npm")
    r = subprocess.run([os.path.join(ROOT, "scripts/npm-pack.sh"), "--out", out], cwd=ROOT,
                       capture_output=True, text=True, check=True)
    tgz = r.stdout.strip().splitlines()[-1]
    new["engines/djs/tarball-bytes"] = os.path.getsize(tgz)
    new["engines/djs/tarball-unpacked"] = json.load(open(os.path.join(out, "pack.json")))[0]["unpackedSize"]
    return new


def loaded(new, group):
    """`new` with `<group>/load`: the 1-minute load average when the measurement started
    (records are taken on a quiet machine, below ~4; D3500)."""
    return {**new, f"{group}/load": round(START_LOAD, 1)}


START_LOAD = os.getloadavg()[0]


def only_engines(args):
    """`--engines a,b` after a subcommand, or None."""
    if len(args) == 3 and args[1] == "--engines":
        return args[2]
    if len(args) != 1:
        sys.exit(__doc__)
    return None


def main():
    args = sys.argv[1:]
    if not args:
        sys.exit(__doc__)
    rows = load()
    if args[0] == "size":
        save(rows, size(rows))
    elif args[0] == "speed":
        n = int(args[2]) if len(args) > 2 and args[1] == "-n" else 3
        build()
        save(rows, loaded(speed(n), "speed"))
    elif args[0] == "startup":
        build()
        save(rows, loaded(startup(), "startup"))
    elif args[0] == "bounds":
        build()
        save(rows, loaded(bounds(), "bounds"))
    elif args[0] == "heap":
        build()
        save(rows, loaded(heap(), "heap"))
    elif args[0] == "bench":
        for at, new in bench():
            save(rows, new, at)
    elif args[0] == "engines":
        save(rows, engines(only_engines(args)))
    elif args[0] == "traps":
        subprocess.run([os.path.join(ROOT, "scripts/bench-engines.sh"), "--setup"], cwd=ROOT, check=True)
        save(rows, traps(only_engines(args)))
    elif args[0] == "tarballs":
        save(rows, tarballs())
    elif args[0] == "ops":
        build()
        save(rows, ops())
    elif args[0] == "bridge":
        subprocess.run([os.path.join(ROOT, "scripts/bench-engines.sh"), "--setup"], cwd=ROOT, check=True)
        save(rows, bridge(only_engines(args)))
    elif args[0] == "all":
        save(rows, size(rows))
        save(rows, loaded(speed(3), "speed"))
        save(rows, loaded(startup(), "startup"))
        save(rows, loaded(bounds(), "bounds"))
        save(rows, loaded(heap(), "heap"))
        save(rows, engines())
        for at, new in bench():
            save(rows, new, at)
    elif args[0] == "set":
        at = None
        if len(args) > 2 and args[1] == "--at":
            at, args = args[2], args[2:]
        kv = args[1:]
        if not kv or len(kv) % 2:
            sys.exit(__doc__)
        save(rows, dict(zip(kv[0::2], kv[1::2])), at)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
