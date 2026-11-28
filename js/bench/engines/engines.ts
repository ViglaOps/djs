// The engines of the benchmarks page, behind one interface: a compiled module (loaded
// once, as a host keeps it), `create` (a new instance and VM, isolated from every other),
// `run` (set the tool answers, evaluate, drain the job queue, read the result string) and
// the instance's linear memory (none for psychoscript, the one engine that is not wasm). scripts/bench-engines.sh fetches and builds them into
// vendor/engines of the primary checkout (DJS_ENGINES overrides the directory).

import { execFileSync } from "node:child_process";
import v8 from "node:v8";
import { runInNewContext } from "node:vm";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { WASI } from "node:wasi";
import { Sandbox } from "../../src/sandbox.ts";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../..");
const common = execFileSync("git", ["rev-parse", "--path-format=absolute", "--git-common-dir"], { cwd: root, encoding: "utf8" }).trim();
export const VENDOR = process.env.DJS_ENGINES ?? join(dirname(common), "vendor/engines");
const NPM = join(VENDOR, "npm/node_modules");
export const PRELUDE = readFileSync(join(here, "prelude.js"), "utf8");
export const PRELUDE_PY = readFileSync(join(here, "prelude.py"), "utf8");

export interface Vm {
  /** Runs a program (`Engine.program`'s output) with `data` as the global `__DATA`; the result string. */
  run(program: string, data: string): string | Promise<string>;
  /** Bytes of the instance's linear memory (wasm memory never shrinks: the high-water mark); null without one. */
  memory(): number | null;
  dispose(): void;
}

/** What a payload is, for hosts whose API needs to know (strings and bytes have their own calls). */
export type Kind = "json" | "string" | "bytes";

/**
 * A VM for the bridge benchmark (js/bench/engines/bridge.ts): values moved between the
 * host and the VM by the best path the engine's embedding offers.
 */
export interface BridgeVm {
  /**
   * Puts a host value into the VM, as the global `__IN` (djs: a handle, as for a run's
   * parameters and a tool's result). `put`, `get` and `call` are sync except in
   * psychoscript, whose runs are promises: they are awaited only when they return one.
   */
  put(v: unknown, kind: Kind): void | Promise<void>;
  /** Reads the value `put` placed back into a host value. */
  get(kind: Kind): unknown;
  /** Runs `program` (`Engine.bridgeProgram`) with the sync host function `tool`; its result. */
  call(program: string, tool: (args: unknown) => unknown): unknown;
  /**
   * For an engine whose `put` and `get` are each a whole run (psychoscript, which keeps no
   * VM between runs): the rest of that run, timed the same way and subtracted. `put`: the
   * same run with nothing crossing; `get`: a run that only puts the value in.
   */
  overhead?: { put(): unknown; get(): unknown };
  memory(): number | null;
  dispose(): void;
}

/** The limits of the runaway-script test (js/bench/engines/traps.ts), the same for every engine where it has them. */
export interface Limits {
  /** Time budget of a run, ms. */
  ms: number;
  /** Heap cap, bytes. */
  memory: number;
}
/** A run's end: its result string, or the error that ended it outside the script. */
export type Outcome = { ok: true; value: string } | { ok: false; error: string };
/** A VM under `Limits`, with the engine's own mechanisms (`Engine.limited`). */
export interface LimitedVm {
  /** Runs `Engine.trapProgram`'s output. */
  run(program: string): Promise<Outcome>;
  memory(): number | null;
  dispose(): void;
}

// ---- V8 heap deltas, for the engine that has no linear memory -------------------------------

let gcFn: (() => void) | undefined;
/** A full collection (V8's `gc`, exposed at run time: no `--expose-gc` needed on the command line). */
export function gc(): void {
  if (!gcFn) {
    v8.setFlagsFromString("--expose-gc");
    gcFn = runInNewContext("gc") as () => void;
  }
  gcFn();
}

/** What `heapPeak` measured, in bytes. */
export interface HeapDelta {
  /** The used heap's high-water mark above the start, plus the growth of external memory (ArrayBuffers). */
  peak: number;
  /** All the heap the run allocated: what the collections freed plus what was left at the end. */
  allocated: number;
  /** Used heap after a final collection, above the start. */
  retained: number;
}

/**
 * The V8 heap `f` takes, measured from outside: two collections, then the used heap as
 * the base; a GCProfiler over `f`. The used heap only falls at a collection, so its peak
 * is the largest size before one or the size at the end. Like wasm's linear memory it
 * counts garbage not yet collected; anything else the process allocates meanwhile counts
 * too, and what existed before (the tool answers' JSON string) does not.
 */
export async function heapPeak(f: () => unknown): Promise<HeapDelta> {
  gc();
  gc();
  const base = v8.getHeapStatistics();
  const prof = new v8.GCProfiler();
  prof.start();
  await f();
  const end = v8.getHeapStatistics();
  const stats = prof.stop().statistics;
  let top = end.used_heap_size;
  let freed = 0;
  for (const s of stats) {
    const before = s.beforeGC.heapStatistics.usedHeapSize;
    top = Math.max(top, before);
    freed += before - s.afterGC.heapStatistics.usedHeapSize;
  }
  gc();
  const after = v8.getHeapStatistics();
  const external = Math.max(0, end.external_memory - base.external_memory);
  return {
    peak: top - base.used_heap_size + external,
    allocated: end.used_heap_size - base.used_heap_size + freed + external,
    retained: after.used_heap_size - base.used_heap_size,
  };
}

/**
 * The used heap a value made by `make` keeps alive after collections, above the start:
 * the median of five tries, at least 0 (the collections' own noise is a few KiB either way).
 */
export async function heapIdle(make: () => unknown): Promise<number> {
  const tries: number[] = [];
  for (let i = 0; i < 5; i++) {
    gc();
    gc();
    const base = v8.getHeapStatistics().used_heap_size;
    const keep = [await make()];
    gc();
    gc();
    tries.push(v8.getHeapStatistics().used_heap_size - base);
    keep.length = 0;
  }
  tries.sort((x, y) => x - y);
  return Math.max(0, tries[2]);
}

export interface Engine {
  name: string;
  /** "heap": no linear memory; memory is measured as V8 heap deltas (`heapPeak`, `heapIdle`). */
  memoryKind?: "heap";
  /** What it is and how it is built, for the page. */
  version: string;
  language: "js" | "python";
  /** Whether it runs TypeScript itself (else the host strips the types first). */
  typescript: boolean;
  /** The wasm files an embedder ships, and the JS glue around them (psychoscript: none, and all its code). */
  files: string[];
  glue: string[];
  load(): Promise<void>;
  create(opts?: { typescript?: boolean }): Vm | Promise<Vm>;
  /** The source the VM evaluates for a workload body. */
  program(body: string): string;
  /** A VM for the bridge benchmark; `path` picks one of the engine's alternatives (`bridgePaths`). */
  bridge?(path?: string): BridgeVm | Promise<BridgeVm>;
  /** The bridge's paths, the default first. */
  bridgePaths?: string[];
  /** The source for a bridge body (JavaScript with `return`, or Python whose last expression is the result). */
  bridgeProgram?(body: string): string;
  /** A fresh VM under `limits`, by the engine's own mechanisms; `limitsUsed` says which. */
  limited?(limits: Limits): LimitedVm | Promise<LimitedVm>;
  limitsUsed?: string;
  /** The source for a runaway-script body (a codemode body, or Python whose last expression is the result). */
  trapProgram?(body: string): string;
}

/** A script that runs a body and leaves its result in `__result`. */
const resultScript = (body: string) => `globalThis.__result = (function () {\n${body}\n})();`;
const silent = { log() {}, info() {}, warn() {}, error() {} };
/** A codemode body as a script whose result string lands in `__result` once its promise settles. */
const asyncResultScript = (body: string) =>
  `(async () => {\n${body}\n})().then((v) => { globalThis.__result = String(v); }, (e) => { globalThis.__result = "ERROR " + e; });`;
/**
 * QuickJS's stack limit under `Limits`, the same in every QuickJS build: what driver.c's
 * 64 KiB stack allows. With the packages' default (1 MiB of their larger stacks) a deep
 * recursion or JSON nesting exhausts the host's own native stack first, which every wasm
 * call frame also uses, and the run ends in a wasm trap (the host's RangeError).
 */
const QJS_STACK = 48 * 1024;
const errorText = (e: unknown) => (e instanceof Error ? `${e.name}: ${e.message}` : String(e));

const tail = 'const __r = await (async () => {\n%BODY%\n})();\nreturn __out.join("\\n") + "\\n=> " + __s(__r);';
/** A codemode body (top-level await and return): djs runs it as given. */
export const bodyProgram = (body: string) => `${PRELUDE}\n${tail.replace("%BODY%", () => body)}`;
/** A script for engines without codemode bodies: an async function whose result lands in `__result`. */
const scriptProgram = (body: string) =>
  `(async () => {\n${bodyProgram(body)}\n})().then((v) => { globalThis.__result = v; }, (e) => { globalThis.__result = "ERROR " + ((e && e.stack) || e); });`;

const compile = (path: string) => WebAssembly.compile(readFileSync(path));
const pkgVersion = (dir: string) => JSON.parse(readFileSync(join(dir, "package.json"), "utf8")).version as string;

// ---- djs ---------------------------------------------------------------------------------

export function djs(wasm = process.env.DJS_WASM ?? join(root, "target/wasm32-unknown-unknown/wasm/djs_wasm.wasm")): Engine {
  let module: WebAssembly.Module;
  return {
    name: "djs",
    version: "djs-wasm, this commit (scripts/build-wasm.sh)",
    language: "js",
    typescript: true,
    files: [wasm],
    glue: [],
    async load() {
      module = await compile(wasm);
    },
    create(opts = {}) {
      const sb = new Sandbox({ module, typescript: opts.typescript, console: { log() {}, info() {}, warn() {}, error() {} } });
      return {
        run: (program, data) => String(sb.run(program, { __DATA: data })),
        // biome-ignore lint: the instance's exports are internal to the Sandbox
        memory: () => (sb as unknown as { x: { memory: WebAssembly.Memory } }).x.memory.buffer.byteLength,
        dispose: () => sb.dispose(),
      };
    },
    program: bodyProgram,
    bridge() {
      let tool: (a: unknown) => unknown = () => undefined;
      const sb = new Sandbox({ module, console: silent, functions: { tool: (a: unknown) => tool(a) } });
      // biome-ignore lint: the Sandbox's own conversions, as `run` uses them for parameters and results
      const inner = sb as unknown as { toHandle(v: unknown): number; readHandle(h: number): unknown; x: any; vm: number };
      let h = 0;
      return {
        put(v) {
          if (h) inner.x.vm_handle_free(inner.vm, h);
          h = inner.toHandle(v);
        },
        get: () => inner.readHandle(h),
        call(program, f) {
          tool = f;
          return sb.run(program);
        },
        memory: () => inner.x.memory.buffer.byteLength,
        dispose: () => sb.dispose(),
      };
    },
    bridgeProgram: (body) => body,
    limitsUsed: "memoryLimit; an AbortSignal that times out, checked between fuel slices (advance with yieldMs)",
    limited(l) {
      const sb = new Sandbox({ module, memoryLimit: l.memory, console: silent });
      return {
        async run(program) {
          const run = sb.begin(program, {}, { start: false });
          try {
            await run.advance({ signal: AbortSignal.timeout(l.ms), yieldMs: 5 });
          } catch (e) {
            return { ok: false, error: `${(e as { kind?: string }).kind ?? "?"}: ${errorText(e)}` };
          }
          if (run.state === "done") return { ok: true, value: String(run.value) };
          if (run.state === "threw") return { ok: false, error: `${run.error?.kind}: ${run.error?.message}` };
          return { ok: false, error: "the run waits on nothing and ended without a result" };
        },
        // biome-ignore lint: the instance's exports are internal to the Sandbox
        memory: () => (sb as unknown as { x: { memory: WebAssembly.Memory } }).x.memory.buffer.byteLength,
        dispose: () => sb.dispose(),
      };
    },
    trapProgram: (body) => body,
  };
}

// ---- quickjs-wasi (QuickJS-NG for WASI, which saves and restores its memory) ----------------

export function quickjsWasi(): Engine {
  const pkg = join(NPM, "quickjs-wasi");
  let QuickJS: any;
  let module: WebAssembly.Module;
  return {
    name: "quickjs-wasi",
    get version() {
      return `quickjs-wasi ${pkgVersion(pkg)} (npm; QuickJS-NG for WASI)`;
    },
    language: "js",
    typescript: false,
    files: [join(pkg, "quickjs.wasm")],
    glue: [join(pkg, "dist/index.js"), join(pkg, "dist/wasi-shim.js")],
    async load() {
      ({ QuickJS } = await import(pathToFileURL(join(pkg, "dist/index.js")).href));
      module = await compile(join(pkg, "quickjs.wasm"));
    },
    async create() {
      const vm = await QuickJS.create({ wasm: module });
      return {
        run(program, data) {
          const s = vm.newString(data);
          vm.setProp(vm.global, "__DATA", s);
          s.dispose();
          vm.evalCode(program).dispose();
          while (vm.executePendingJobs() > 0);
          const k = vm.newString("__result");
          const r = vm.getProp(vm.global, k);
          k.dispose();
          const v = vm.dump(r);
          r.dispose();
          return String(v);
        },
        memory: () => vm.exports.memory.buffer.byteLength,
        dispose: () => vm.dispose(),
      };
    },
    program: scriptProgram,
    // Its API offers a walk over handles (hostToHandle, dump) besides JSON text.
    bridgePaths: ["json", "handles"],
    async bridge(path = "json") {
      const vm = await QuickJS.create({ wasm: module });
      const g = vm.global;
      const JSONh = vm.getProp(g, vm.newString("JSON"));
      const parse = vm.getProp(JSONh, vm.newString("parse"));
      const stringify = vm.getProp(JSONh, vm.newString("stringify"));
      const key = vm.newString("__IN");
      let tool: (a: unknown) => unknown = () => undefined;
      const toVm = (v: unknown, kind: Kind) => {
        if (kind !== "json" || path === "handles") return vm.hostToHandle(v);
        const s = vm.newString(JSON.stringify(v));
        const r = vm.callFunction(parse, vm.undefined, s);
        s.dispose();
        return r;
      };
      const toHost = (h: any, kind: Kind) => {
        if (kind !== "json" || path === "handles") return vm.dump(h);
        const s = vm.callFunction(stringify, vm.undefined, h);
        const v = JSON.parse(s.toString());
        s.dispose();
        return v;
      };
      const fn = vm.newFunction("tool", (a: any) => {
        const r = tool(toHost(a, "json"));
        return toVm(r, typeof r === "string" ? "string" : "json");
      });
      vm.setProp(g, vm.newString("tool"), fn);
      return {
        put(v, kind) {
          const h = toVm(v, kind);
          vm.setProp(g, key, h);
          h.dispose();
        },
        get(kind) {
          const h = vm.getProp(g, key);
          const v = toHost(h, kind);
          h.dispose();
          return v;
        },
        call(program, f) {
          tool = f;
          vm.evalCode(program).dispose();
          const r = vm.getProp(g, vm.newString("__result"));
          const v = vm.dump(r);
          r.dispose();
          return v;
        },
        memory: () => vm.exports.memory.buffer.byteLength,
        dispose: () => vm.dispose(),
      };
    },
    bridgeProgram: resultScript,
    limitsUsed: "memoryLimit, maxStackSize (48 KiB) and interruptHandler (a deadline) of QuickJS.create",
    async limited(l) {
      let deadline = 0;
      const vm = await QuickJS.create({ wasm: module, memoryLimit: l.memory, maxStackSize: QJS_STACK, interruptHandler: () => deadline !== 0 && Date.now() > deadline });
      return {
        async run(program) {
          deadline = Date.now() + l.ms;
          try {
            vm.evalCode(program).dispose();
            while (vm.executePendingJobs() > 0);
          } catch (e) {
            const trap = e instanceof WebAssembly.RuntimeError || (e instanceof RangeError && /call stack/.test(e.message));
            return { ok: false, error: `${trap ? "wasm trap: " : ""}${errorText(e)}` };
          }
          const k = vm.newString("__result");
          const r = vm.getProp(vm.global, k);
          k.dispose();
          const v = vm.dump(r);
          r.dispose();
          return { ok: true, value: String(v) };
        },
        memory: () => vm.exports.memory.buffer.byteLength,
        dispose: () => {
          try {
            vm.dispose();
          } catch {}
        },
      };
    },
    trapProgram: asyncResultScript,
  };
}

// ---- quickjs-emscripten (Bellard's QuickJS and QuickJS-NG, built with emscripten) -----------

export function quickjsEmscripten(flavor: "bellard" | "ng"): Engine {
  const name = flavor === "ng" ? "@jitl/quickjs-ng-wasmfile-release-sync" : "@jitl/quickjs-wasmfile-release-sync";
  const pkg = join(NPM, name);
  const core = join(NPM, "quickjs-emscripten-core");
  const wasm = join(pkg, "dist/emscripten-module.wasm");
  let variant: unknown;
  let api: any;
  return {
    name: flavor === "ng" ? "quickjs-emscripten (ng)" : "quickjs-emscripten",
    get version() {
      return `quickjs-emscripten ${pkgVersion(pkg)}, ${flavor === "ng" ? "QuickJS-NG 0.12.1" : "QuickJS 2025-09-13"} (npm ${name})`;
    },
    language: "js",
    typescript: false,
    files: [wasm],
    glue: [join(pkg, "dist/emscripten-module.mjs"), join(pkg, "dist/ffi.mjs"), join(core, "dist/index.mjs")],
    async load() {
      api = await import(pathToFileURL(join(core, "dist/index.mjs")).href);
      const base = (await import(pathToFileURL(join(pkg, "dist/index.mjs")).href)).default;
      const module = await compile(wasm);
      variant = api.newVariant(base, { wasmModule: module });
    },
    async create() {
      // A module per VM: a fresh instance, isolated, its memory measured alone.
      const m = await api.newQuickJSWASMModuleFromVariant(variant);
      const ctx = m.newContext();
      return {
        run(program, data) {
          const s = ctx.newString(data);
          ctx.setProp(ctx.global, "__DATA", s);
          s.dispose();
          const r = ctx.evalCode(program);
          if (r.error) {
            const e = ctx.dump(r.error);
            r.error.dispose();
            throw new Error(JSON.stringify(e));
          }
          r.value.dispose();
          for (;;) {
            const j = ctx.runtime.executePendingJobs();
            if (j.error) {
              j.error.dispose();
              throw new Error("job failed");
            }
            if (j.value === 0) break;
          }
          const v = ctx.getProp(ctx.global, "__result");
          const out = ctx.dump(v);
          v.dispose();
          return String(out);
        },
        memory: () => m.getWasmMemory().buffer.byteLength,
        dispose: () => {
          ctx.dispose();
        },
      };
    },
    program: scriptProgram,
    // In: JSON text parsed in the VM, or objects built through handles (newObject,
    // setProp). Out: `dump` is JSON text made in the VM either way.
    bridgePaths: ["json", "handles"],
    async bridge(path = "json") {
      const m = await api.newQuickJSWASMModuleFromVariant(variant);
      const ctx = m.newContext();
      const JSONh = ctx.getProp(ctx.global, "JSON");
      const parse = ctx.getProp(JSONh, "parse");
      const build = (v: unknown): any => {
        if (v === null) return ctx.null;
        if (typeof v === "string") return ctx.newString(v);
        if (typeof v === "number") return ctx.newNumber(v);
        if (typeof v === "boolean") return v ? ctx.true : ctx.false;
        if (Array.isArray(v)) {
          const a = ctx.newArray();
          v.forEach((x, i) => {
            const h = build(x);
            ctx.setProp(a, i, h);
            h.dispose();
          });
          return a;
        }
        const o = ctx.newObject();
        for (const [k, x] of Object.entries(v as object)) {
          const h = build(x);
          ctx.setProp(o, k, h);
          h.dispose();
        }
        return o;
      };
      const toVm = (v: unknown, kind: Kind) => {
        if (kind === "string") return ctx.newString(v as string);
        if (kind === "bytes") return ctx.newArrayBuffer(v as Uint8Array);
        if (path === "handles") return build(v);
        const s = ctx.newString(JSON.stringify(v));
        const r = ctx.unwrapResult(ctx.callFunction(parse, ctx.undefined, s));
        s.dispose();
        return r;
      };
      const toHost = (h: any, kind: Kind) => {
        if (kind === "bytes") {
          const b = ctx.getArrayBuffer(h);
          const copy = b.value.slice();
          b.dispose();
          return copy;
        }
        return ctx.dump(h);
      };
      let tool: (a: unknown) => unknown = () => undefined;
      const fn = ctx.newFunction("tool", (a: any) => {
        const r = tool(ctx.dump(a));
        return toVm(r, typeof r === "string" ? "string" : "json");
      });
      ctx.setProp(ctx.global, "tool", fn);
      fn.dispose();
      return {
        put(v, kind) {
          const h = toVm(v, kind);
          ctx.setProp(ctx.global, "__IN", h);
          h.dispose();
        },
        get(kind) {
          const h = ctx.getProp(ctx.global, "__IN");
          const v = toHost(h, kind);
          h.dispose();
          return v;
        },
        call(program, f) {
          tool = f;
          ctx.unwrapResult(ctx.evalCode(program)).dispose();
          const r = ctx.getProp(ctx.global, "__result");
          const v = ctx.dump(r);
          r.dispose();
          return v;
        },
        memory: () => m.getWasmMemory().buffer.byteLength,
        dispose: () => {
          parse.dispose();
          JSONh.dispose();
          ctx.dispose();
        },
      };
    },
    bridgeProgram: resultScript,
    limitsUsed: "runtime.setMemoryLimit, setMaxStackSize (48 KiB), setInterruptHandler(shouldInterruptAfterDeadline)",
    async limited(l) {
      const m = await api.newQuickJSWASMModuleFromVariant(variant);
      const rt = m.newRuntime();
      rt.setMemoryLimit(l.memory);
      rt.setMaxStackSize(QJS_STACK);
      const ctx = rt.newContext();
      return {
        async run(program) {
          rt.setInterruptHandler(api.shouldInterruptAfterDeadline(Date.now() + l.ms));
          try {
            return runIn(program);
          } catch (e) {
            // A wasm trap (the module's stack ran out): the module is in an unknown state.
            return { ok: false, error: `wasm trap: ${errorText(e)}` };
          }
        },
        memory: () => m.getWasmMemory().buffer.byteLength,
        dispose: () => {
          try {
            ctx.dispose();
            rt.dispose();
          } catch {}
        },
      };
      function runIn(program: string): Outcome {
          const r = ctx.evalCode(program);
          if (r.error) {
            const e = ctx.dump(r.error);
            r.error.dispose();
            return { ok: false, error: typeof e === "object" && e ? `${e.name}: ${e.message}` : String(e) };
          }
          r.value.dispose();
          for (;;) {
            const j = rt.executePendingJobs();
            if (j.error) {
              const e = ctx.dump(j.error);
              j.error.dispose();
              return { ok: false, error: typeof e === "object" && e ? `${e.name}: ${e.message}` : String(e) };
            }
            if (j.value === 0) break;
          }
          const v = ctx.getProp(ctx.global, "__result");
          const out = ctx.dump(v);
          v.dispose();
          return { ok: true, value: String(out) };
      }
    },
    trapProgram: asyncResultScript,
  };
}

// ---- QuickJS releases built with wasi-sdk (js/bench/engines/driver.c) ----------------------

export function quickjsBuilt(flavor: "bellard" | "ng"): Engine {
  const dir = join(VENDOR, "build");
  const wasm = join(dir, flavor === "ng" ? "quickjs-ng.wasm" : "quickjs.wasm");
  let module: WebAssembly.Module;
  const enc = new TextEncoder();
  const dec = new TextDecoder();
  /** A new instance and VM; `host` serves the driver's `tool` (env.bench_host). */
  const instantiate = async (host: (args: string) => unknown = () => undefined) => {
    const wasi = new WASI({ version: "preview1", returnOnExit: true });
    let x: any;
    const env = {
      // The argument's JSON at (p, n); the result's bytes in malloc'd memory, its length
      // and kind (0 JSON, 1 a string) written at `lenp` and `kindp`.
      bench_host(p: number, n: number, lenp: number, kindp: number) {
        const r = host(dec.decode(new Uint8Array(x.memory.buffer, p, n)));
        const kind = typeof r === "string" ? 1 : 0;
        const [q, len] = putBytes(enc.encode(kind ? (r as string) : JSON.stringify(r)));
        const dv = new DataView(x.memory.buffer);
        dv.setUint32(lenp, len, true);
        dv.setInt32(kindp, kind, true);
        return q;
      },
    };
    const instance = await WebAssembly.instantiate(module, { ...wasi.getImportObject(), env } as WebAssembly.Imports);
    wasi.initialize(instance);
    x = instance.exports as any;
    if (x.bench_new() !== 0) throw new Error("bench_new failed");
    /** Bytes into malloc'd memory, NUL-terminated (JS_Eval and JS_ParseJSON need it). */
    const putBytes = (b: Uint8Array): [number, number] => {
      const p = x.malloc(b.length + 1);
      const m = new Uint8Array(x.memory.buffer, p, b.length + 1);
      m.set(b);
      m[b.length] = 0;
      return [p, b.length];
    };
    /** A string into malloc'd memory of its exact UTF-8 size, encoded in place (no intermediate array). */
    const put = (s: string): [number, number] => {
      const n = Buffer.byteLength(s, "utf8");
      const p = x.malloc(n + 1);
      enc.encodeInto(s, new Uint8Array(x.memory.buffer, p, n));
      new Uint8Array(x.memory.buffer)[p + n] = 0;
      return [p, n];
    };
    return { x, put, putBytes };
  };
  return {
    name: flavor === "ng" ? "quickjs-ng" : "quickjs",
    get version() {
      return existsSync(wasm + ".version") ? readFileSync(wasm + ".version", "utf8").trim() : "?";
    },
    language: "js",
    typescript: false,
    files: [wasm],
    glue: [],
    async load() {
      module = await compile(wasm);
    },
    async create() {
      const { x, put } = await instantiate();
      return {
        run(program, data) {
          const [dp, dl] = put(data);
          x.bench_set_global(dp, dl);
          x.free(dp);
          const [pp, pl] = put(program);
          const ok = x.bench_eval(pp, pl);
          x.free(pp);
          const s = dec.decode(new Uint8Array(x.memory.buffer, x.bench_result_ptr(), x.bench_result_len()));
          if (ok !== 0) throw new Error(s);
          return s;
        },
        memory: () => x.memory.buffer.byteLength,
        dispose: () => x.bench_free(),
      };
    },
    program: scriptProgram,
    async bridge() {
      let tool: (a: unknown) => unknown = () => undefined;
      const { x, put, putBytes } = await instantiate((args) => tool(JSON.parse(args)));
      const out = () => new Uint8Array(x.memory.buffer, x.bench_out_ptr(), x.bench_out_len());
      return {
        put(v, kind) {
          const [p, n] = kind === "bytes" ? putBytes(v as Uint8Array) : put(kind === "string" ? (v as string) : JSON.stringify(v));
          const rc = x.bench_put(kind === "json" ? 0 : kind === "string" ? 1 : 2, p, n);
          x.free(p);
          if (rc !== 0) throw new Error("bench_put failed");
        },
        get(kind) {
          x.bench_get(kind === "json" ? 0 : kind === "string" ? 1 : 2);
          if (kind === "bytes") return out().slice();
          const s = dec.decode(out());
          return kind === "json" ? JSON.parse(s) : s;
        },
        call(program, f) {
          tool = f;
          const [pp, pl] = put(program);
          const ok = x.bench_eval(pp, pl);
          x.free(pp);
          const s = dec.decode(new Uint8Array(x.memory.buffer, x.bench_result_ptr(), x.bench_result_len()));
          if (ok !== 0) throw new Error(s);
          return s;
        },
        memory: () => x.memory.buffer.byteLength,
        dispose: () => x.bench_free(),
      };
    },
    bridgeProgram: resultScript,
    limitsUsed: "JS_SetMemoryLimit, an interrupt handler with a deadline, JS_SetMaxStackSize (48 KiB, of its 64 KiB stack), in driver.c",
    async limited(l) {
      const { x, put } = await instantiate();
      x.bench_set_limits(l.memory, l.ms);
      return {
        async run(program) {
          const [pp, pl] = put(program);
          let ok: number;
          try {
            ok = x.bench_eval(pp, pl);
          } catch (e) {
            // A wasm trap: the instance is in an unknown state.
            return { ok: false, error: `wasm trap: ${errorText(e)}` };
          }
          x.free(pp);
          const s = dec.decode(new Uint8Array(x.memory.buffer, x.bench_result_ptr(), x.bench_result_len()));
          return ok === 0 ? { ok: true, value: s } : { ok: false, error: s };
        },
        memory: () => x.memory.buffer.byteLength,
        dispose: () => {
          try {
            x.bench_free();
          } catch {}
        },
      };
    },
    trapProgram: asyncResultScript,
  };
}

// ---- monty (pydantic's Python subset), its wasm component ---------------------------------

/**
 * Monty's wasm build: the component `@pydantic/monty/wasm` runs in worker threads,
 * instantiated here on the calling thread the way its worker does (no filesystem,
 * environment or network), so a run is timed without a thread hop. The run is one `feed`
 * of the program, its value the last expression's.
 */
export function monty(): Engine {
  const pkg = join(NPM, "@pydantic/monty");
  const dir = join(pkg, "dist/worker/component");
  let modules: Record<string, WebAssembly.Module>;
  let instantiate: any;
  let WASIShim: any;
  let names: string[];
  let ArenaEncoder: any;
  let decodeArena: any;
  let decodeValue: any;
  const engine: Engine = {
    name: "monty",
    get version() {
      return `monty ${pkgVersion(pkg)} (npm @pydantic/monty, its wasm component)`;
    },
    language: "python",
    typescript: false,
    get files() {
      return readdirSync(dir).filter((f) => f.endsWith(".wasm")).map((f) => join(dir, f));
    },
    glue: [join(dir, "monty.component.js")],
    async load() {
      ({ COMPONENT_MODULE_NAMES: names } = await import(pathToFileURL(join(pkg, "dist/worker/componentModules.js")).href));
      ({ instantiate } = await import(pathToFileURL(join(dir, "monty.component.js")).href));
      ({ WASIShim } = await import(pathToFileURL(join(NPM, "@bytecodealliance/preview2-shim/dist/common/instantiation.js")).href));
      modules = Object.fromEntries(await Promise.all(names.map(async (n) => [n, await compile(join(dir, n))])));
      ({ ArenaEncoder, decodeArena, decodeValue } = await import(pathToFileURL(join(pkg, "dist/worker/value.js")).href));
    },
    async create() {
      const { dispatch, ok, memories } = await instantiateMonty();
      return {
        run(program, data) {
          const r = ok(dispatch({ tag: "feed", val: { code: program, inputs: [{ name: "__DATA", value: 0 }], values: { nodes: [{ tag: "text", val: data }] }, skipTypeCheck: true, cwd: "/" } }));
          const done = r.events.find((e: any) => e.tag === "complete");
          if (!done) throw new Error(`monty stopped with ${r.events.map((e: any) => e.tag).join(", ")}`);
          const node = done.val.values.nodes[done.val.value];
          if (node.tag !== "text") throw new Error(`monty returned ${node.tag}`);
          return node.val;
        },
        memory: () => memories.reduce((s, m) => s + m.buffer.byteLength, 0),
        dispose() {},
      };
    },
    program: (body) =>
      `${PRELUDE_PY}\n__result = None\n${body}\n"\\n".join(__out) + "\\n=> " + ("undefined" if __result is None else __s(__result))`,
    // JSON-like values go in and out as JSON text, with json.loads and json.dumps in the
    // sandbox, or as its API's value arena, which the canonical ABI lowers into the
    // component (measured slower for all but the smallest values). Strings, bytes, a
    // tool's arguments and results always go as the arena.
    bridgePaths: ["json", "values"],
    async bridge(path = "json") {
      const { dispatch, ok, memories } = await instantiateMonty();
      const feed = (code: string, inputs: { name: string; value: number }[] = [], values: unknown = { nodes: [] }) =>
        ok(dispatch({ tag: "feed", val: { code, inputs, values, skipTypeCheck: true, cwd: "/" } }));
      const result = (r: any) => {
        const done = r.events.find((e: any) => e.tag === "complete");
        if (!done) throw new Error(`monty stopped with ${r.events.map((e: any) => e.tag).join(", ")}`);
        return decodeValue({ root: done.val.value, nodes: done.val.values.nodes });
      };
      const json = (kind: Kind) => path === "json" && kind === "json";
      if (path === "json") feed("import json");
      return {
        put(v, kind) {
          if (json(kind)) {
            feed("__IN = json.loads(__P)", [{ name: "__P", value: 0 }], { nodes: [{ tag: "text", val: JSON.stringify(v) }] });
          } else {
            const e = new ArenaEncoder();
            const root = e.push(v);
            feed("__IN = __P", [{ name: "__P", value: root }], e.finish());
          }
        },
        get(kind) {
          return json(kind) ? JSON.parse(result(feed("json.dumps(__IN)")) as string) : result(feed("__IN"));
        },
        call(program, f) {
          let r = feed(program, [{ name: "tool", value: 0 }], { nodes: [{ tag: "function", val: { name: "tool" } }] });
          for (;;) {
            const call = r.events.find((e: any) => e.tag === "function-call");
            if (!call) return result(r);
            const get = decodeArena(call.val.values);
            const out = f(get(call.val.args[0]));
            const e = new ArenaEncoder();
            const root = e.push(out);
            r = ok(dispatch({ tag: "resume-call", val: { callId: call.val.callId, outcome: { tag: "return-value", val: root }, values: e.finish() } }));
          }
        },
        memory: () => memories.reduce((s, m) => s + m.buffer.byteLength, 0),
        dispose() {},
      };
    },
    bridgeProgram: (body) => body,
    limitsUsed: "its ResourceLimits: maxFeedDurationSecs and maxMemory; its default recursion limit",
    async limited(l) {
      const { dispatch, memories } = await instantiateMonty({ maxFeedDurationMicros: BigInt(l.ms * 1000), maxMemoryBytes: BigInt(l.memory) });
      return {
        async run(program) {
          let r: any;
          try {
            r = dispatch({ tag: "feed", val: { code: program, inputs: [], values: { nodes: [] }, skipTypeCheck: true, cwd: "/" } });
          } catch (e) {
            return { ok: false, error: `wasm trap: ${errorText(e)}` };
          }
          const bad = r.events.find((e: any) => e.tag === "error" || e.tag === "fatal-error");
          if (bad) return { ok: false, error: `${bad.tag}: ${typeof bad.val === "string" ? bad.val : (bad.val.message ?? bad.val.traceback)}` };
          const done = r.events.find((e: any) => e.tag === "complete");
          if (!done) return { ok: false, error: `stopped with ${r.events.map((e: any) => e.tag).join(", ")}` };
          const node = done.val.values.nodes[done.val.value];
          return { ok: true, value: node.tag === "text" ? node.val : JSON.stringify(node) };
        },
        memory: () => memories.reduce((s, m) => s + m.buffer.byteLength, 0),
        dispose() {},
      };
    },
    trapProgram: (body) => body,
  };
  return engine;

  async function instantiateMonty(limits?: Record<string, bigint>) {
    const memories: WebAssembly.Memory[] = [];
    const core = async (m: WebAssembly.Module, imports: WebAssembly.Imports) => {
      const i = await WebAssembly.instantiate(m, imports);
      const mem = Object.values(i.exports).find((e) => e instanceof WebAssembly.Memory);
      if (mem) memories.push(mem as WebAssembly.Memory);
      return i;
    };
    const shim = new WASIShim({ sandbox: { preopens: {}, env: {}, args: [] } }).getImportObject();
    const deny = () => {
      throw new Error("monty requested process exit");
    };
    const imports = { ...shim, "wasi:cli/exit": { exit: deny, exitWithCode: deny } };
    const c = await instantiate((p: string) => modules[p.replace(/^\.\//, "")], imports, core);
    const dispatch = c.worker.dispatch;
    const ok = (r: any) => {
      const bad = r.events.find((e: any) => e.tag === "error" || e.tag === "fatal-error" || e.tag === "typing-error");
      if (bad) throw new Error(typeof bad.val === "string" ? bad.val : bad.val.traceback || bad.val.message);
      return r;
    };
    ok(dispatch({ tag: "configure", val: { scriptName: "bench.py", typeCheck: false, typeCheckFormat: "concise", typeCheckColor: false, ...(limits ? { limits } : {}) } }));
    return { dispatch, ok, memories };
  }
}

// ---- psychoscript (a JavaScript interpreter written in JavaScript) ---------------------------

/**
 * Psychoscript: no wasm. Its compiler and bytecode VM are JavaScript that runs in the host's
 * own engine, so `load` is importing the package, and there is no linear memory: its memory
 * is measured as V8 heap deltas (`memoryKind`, `heapPeak`).
 * A VM is a `Runtime`: a fresh one per run, though its realm is built inside every
 * `execute` anyway. It runs codemode bodies as given (top-level await and return); the tool
 * answers go in as a binding, the run's result string comes back as its value.
 */
export function psychoscript(): Engine {
  const pkg = join(NPM, "psychoscript");
  let api: any;
  const exec = async (rt: any, code: unknown, opts?: unknown) => {
    const r = await rt.execute(code, opts);
    if (!r.ok) throw new Error(`psychoscript: ${r.error.kind}: ${r.error.message}`);
    return r.value;
  };
  return {
    name: "psychoscript",
    memoryKind: "heap",
    get version() {
      return `psychoscript ${pkgVersion(pkg)} (npm; JavaScript, no wasm)`;
    },
    language: "js",
    typescript: false,
    files: [],
    /** What its import loads: the package's modules and bytecode (its Effect API left out) and acorn's ES module. */
    get glue() {
      const dist = join(pkg, "dist");
      const code = (readdirSync(dist, { recursive: true }) as string[]).filter((f) => /\.(js|json)$/.test(f) && !f.startsWith("effect/"));
      return [...code.map((f) => join(dist, f)), join(NPM, "acorn/dist/acorn.mjs")];
    },
    async load() {
      api = await import(pathToFileURL(join(pkg, "dist/index.js")).href);
    },
    create() {
      const rt = api.Runtime.make({});
      return {
        run: async (program, data) => String(await exec(rt, program, { bindings: { __DATA: data } })),
        memory: () => null,
        dispose() {},
      };
    },
    program: bodyProgram,
    // A value crosses only as a host function's result (in) or a run's result (out), each
    // copied; strings are the host's own and cross as they are. Every put and get is a
    // whole run, whose rest `overhead` times. Bytes cannot cross out: they come out as
    // base64 text, as its error message advises, and are decoded on the host.
    bridge() {
      let val: unknown;
      let tool: (a: unknown) => unknown = () => undefined;
      const { Host } = api;
      const rt = api.Runtime.make({
        globals: () => ({ get: Host.fn(() => val), none: Host.fn(() => undefined), tool: Host.fn(([a]: unknown[]) => tool(a)) }),
      });
      const compile = (src: string) => {
        const c = rt.compile(src);
        if (!c.ok) throw new Error(`psychoscript: ${c.error.message}`);
        return c.compiled;
      };
      const none = compile("none(); return 0");
      const put = compile("get(); return 0");
      const get = compile("return get()");
      const getBytes = compile("return get().toBase64()");
      return {
        async put(v) {
          val = v;
          await exec(rt, put);
        },
        async get(kind) {
          if (kind === "bytes") return Uint8Array.from(Buffer.from((await exec(rt, getBytes)) as string, "base64"));
          return exec(rt, get);
        },
        overhead: {
          put: () => exec(rt, none),
          get: () => exec(rt, put),
        },
        call(program, f) {
          tool = f;
          return exec(rt, program);
        },
        memory: () => null,
        dispose() {},
      };
    },
    bridgeProgram: (body) => body,
    limitsUsed: "limits.timeoutMs; its fixed caps (strings of 2^24 characters, arrays of 10 million elements, 32 levels across the host boundary); it has no memory limit",
    limited(l) {
      const rt = api.Runtime.make({ limits: { timeoutMs: l.ms } });
      return {
        async run(program) {
          try {
            const r = await rt.execute(program);
            return r.ok ? { ok: true, value: String(r.value) } : { ok: false, error: `${r.error.kind}: ${r.error.message}` };
          } catch (e) {
            return { ok: false, error: errorText(e) };
          }
        },
        memory: () => null,
        dispose() {},
      };
    },
    trapProgram: (body) => body,
  };
}

export function allJs(): Engine[] {
  return [djs(), quickjsWasi(), quickjsBuilt("ng"), quickjsBuilt("bellard"), quickjsEmscripten("ng"), quickjsEmscripten("bellard")];
}
