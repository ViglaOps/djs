// Huge inputs and results (0318): the host reads the module's pointers and lengths as
// unsigned, so a run whose wasm memory passes 2 GiB still hands its results over, and a
// huge split ends in the ordinary out-of-memory error instead of a trap or a long run.

import { test } from "node:test";
import assert from "node:assert/strict";
import { Sandbox, loadModule } from "../src/index.ts";
import { djsExports, OPS, SIGNED_OPS } from "../src/abi.ts";

/** The runs that need several GiB of memory and seconds each: opt in with DJS_TEST_HUGE=1. */
const huge = process.env.DJS_TEST_HUGE === "1";

test("results past 2 GiB come out unsigned, the i32 operations' signed", () => {
  // A stand-in for an instance whose every operation returns 0x8000_0010 (as `djs`'s i32).
  const module = new WebAssembly.Module(new Uint8Array([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0]));
  const has = OPS.indexOf("djs_has");
  const djs = (op: number) => (op === has ? 1 : 0x8000_0010 | 0);
  const x = djsExports(module, { exports: { djs, memory: new WebAssembly.Memory({ initial: 1 }) } } as unknown as WebAssembly.Instance) as Record<string, () => number>;
  for (const op of OPS) {
    if (op === "djs_has") continue;
    assert.equal(x[op](), SIGNED_OPS.includes(op) ? -0x7fff_fff0 : 0x8000_0010, op);
  }
});

test("split('') past the cap is out of memory at once", async () => {
  await loadModule();
  const sb = new Sandbox({ memoryLimit: 64 << 20 });
  const t = Date.now();
  assert.throws(() => sb.run(`"x".repeat(5e7).split("").length`), /out of memory/);
  // (A few ms; it took seconds when the pieces were cut before the array failed.)
  assert.ok(Date.now() - t < 1000, `${Date.now() - t} ms`);
  sb.dispose();
});

test("a run whose memory passes 2 GiB snapshots and loads", { skip: !huge && "set DJS_TEST_HUGE=1 (needs ~3 GiB, ~3 s)" }, async () => {
  await loadModule();
  const opts = { asyncFunctions: { wait: () => 0 } };
  const sb = new Sandbox(opts);
  const run = sb.begin(`const keep = "x".repeat(7e8); keep.indexOf("y"); const n = await wait(); return keep.length + n;`);
  assert.equal(run.calls.length, 1);
  // The snapshot's temporary copies take the module's memory past 2 GiB.
  const snap = run.snapshot();
  sb.dispose();
  const again = new Sandbox(opts);
  const loaded = again.loadSnapshot(snap);
  loaded.settle(loaded.calls[0].id, { ok: true, value: 1 });
  await loaded.advance();
  assert.equal(loaded.value, 7e8 + 1);
  again.dispose();
});
