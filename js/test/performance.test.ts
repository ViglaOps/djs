// performance.now() and performance.timeOrigin (0324): ms since the run began, from the
// sandbox's clock, which moves between slices (and with results in deterministic mode).
// The origin is heap state: a loaded snapshot's run goes on from it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadModule, Sandbox, type SandboxOptions } from "../src/sandbox.ts";

const T = 1_700_000_000_000;

test("performance: a frozen object; now() and timeOrigin from the run's start, Date in whole ms", async () => {
  const module = await loadModule();
  let t = T + 0.25;
  const sb = new Sandbox({ module, now: () => t, functions: { tick: (ms: unknown) => void (t += ms as number) } });
  const shape = `return [typeof performance.now, performance.now.length, Object.isFrozen(performance),
    String(performance), "timeOrigin" in performance, Object.keys(performance).length].join()`;
  assert.equal(sb.run(shape), "function,0,true,[object Performance],true,0");
  // A sync host call ends the slice: the clock the next one sets has moved.
  const code = `const a = performance.now(); tick(2.5); const b = performance.now();
    return [a, b, performance.timeOrigin, Date.now(), new Date().getTime()];`;
  assert.deepEqual(sb.run(code), [0, 2.5, T + 0.25, T + 2, T + 2]);
  // Each run has its own origin.
  assert.deepEqual(sb.run(code), [0, 2.5, T + 2.75, T + 5, T + 5]);
  sb.dispose();
});

test("performance with the default clock: sub-ms, moving between slices, Date.now() the host's", async () => {
  const module = await loadModule();
  const sb = new Sandbox({ module, fuelSlice: 1000 });
  const before = Date.now();
  const [origin, first, last, date] = sb.run(`
    const first = performance.now();
    let last = first;
    for (let i = 0; i < 1e6 && last - first < 2; i++) last = performance.now();
    return [performance.timeOrigin, first, last, Date.now()];
  `) as number[];
  const after = Date.now();
  assert.ok(origin >= before && origin < after + 1, `${origin} in [${before}, ${after}]`);
  assert.ok(first >= 0 && first < last && last - first >= 2, `${first} < ${last}`);
  assert.ok(Number.isInteger(date) && date >= before && date <= after);
  sb.dispose();
});

test("performance in deterministic mode (pi's case): moves only when a result is applied", async () => {
  const module = await loadModule();
  const opts: SandboxOptions = { module, deterministic: { startedAt: T, seed: 1 }, now: T + 1000, asyncFunctions: { tool: () => 0 } };
  const code = `const a = performance.now(); let s = 0; for (let i = 0; i < 1e5; i++) s += i;
    const b = performance.now(); await tool(); return [a, b, performance.now(), performance.timeOrigin, Date.now()];`;
  const want = [0, 0, 1000, T, T + 1000];
  const sb = new Sandbox({ ...opts, fuelSlice: 1000 });
  assert.deepEqual(await sb.runAsync(code), want);
  sb.dispose();
  // Driven by the host, then re-run from its deliveries in a new sandbox.
  const host = new Sandbox(opts);
  const run = host.begin(code);
  run.settle(run.calls[0].id, { ok: true, value: 1 });
  await run.advance();
  assert.deepEqual(run.value, want);
  const deliveries = [...run.deliveries];
  host.dispose();
  const again = new Sandbox({ ...opts, now: T + 5000 });
  const rerun = again.begin(code, {}, { deliveries });
  assert.deepEqual(rerun.value, want);
  again.dispose();
});

test("a loaded run's performance goes on from its origin", async () => {
  const module = await loadModule();
  const code = `const a = performance.now(); await tool(); return [a, performance.now(), performance.timeOrigin];`;
  // Default mode: the time it was suspended counts.
  const sb = new Sandbox({ module, now: T, asyncFunctions: { tool: () => 0 } });
  const snap = sb.begin(code).snapshot();
  sb.dispose();
  const later = new Sandbox({ module, now: T + 60_000, asyncFunctions: { tool: () => 0 } });
  const run = later.loadSnapshot(snap);
  run.settle(run.calls[0].id, { ok: true, value: 1 });
  await run.advance();
  assert.deepEqual(run.value, [0, 60_000, T]);
  later.dispose();
  // Deterministic: the clock moves to the result's time.
  const det = (now: number): SandboxOptions => ({ module, deterministic: { startedAt: T, seed: 1 }, now, asyncFunctions: { tool: () => 0 } });
  const a = new Sandbox(det(T));
  const dsnap = a.begin(code).snapshot();
  a.dispose();
  const b = new Sandbox(det(T + 1000));
  const drun = b.loadSnapshot(dsnap);
  drun.settle(drun.calls[0].id, { ok: true, value: 1 });
  await drun.advance();
  assert.deepEqual(drun.value, [0, 1000, T]);
  b.dispose();
});
