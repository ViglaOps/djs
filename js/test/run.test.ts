// Host-driven runs (0179, docs/guide/js-api.md "Runs the host drives"):
// `begin` runs to an idle point, the host settles the open async calls itself, `advance`
// continues; `Sandbox.loadSnapshot` continues a run from a snapshot.

import { test } from "node:test";
import assert from "node:assert/strict";
import { type JournalEntry, loadModule, Sandbox, SandboxError } from "../src/sandbox.ts";

const BODY = `
  console.log("before");
  const r = await sleep(ms);
  console.log("after", r);
  return r + 1;
`;

function capture(): { lines: string[]; console: Console } {
  const lines: string[] = [];
  const log = (...a: unknown[]) => void lines.push(a.map(String).join(" "));
  return { lines, console: { log, info: log, warn: log, error: log } as unknown as Console };
}

test("begin stops at the idle point; settle and advance finish the run", async () => {
  const module = await loadModule();
  let called = 0;
  const out = capture();
  const sb = new Sandbox({ module, console: out.console, asyncFunctions: { sleep: () => void called++ } });
  const run = sb.begin(BODY, { ms: 5 });
  assert.equal(run.state, "idle");
  assert.deepEqual(run.calls.map((c) => [c.fn, c.args]), [["sleep", [5]]]);
  assert.equal(called, 0, "a host-driven run never calls async functions itself");
  assert.throws(() => sb.run("return 1"), (e: SandboxError) => e.kind === "misuse");
  await run.advance(); // nothing settled: still idle
  assert.equal(run.state, "idle");
  run.settle(run.calls[0].id, { ok: true, value: 41 });
  assert.equal(run.calls.length, 0);
  await run.advance();
  assert.equal(run.state, "done");
  assert.equal(run.value, 42);
  assert.deepEqual(out.lines, ["before", "after 41"]);
  assert.equal(sb.run("return 1"), 1, "the sandbox runs again after the run ended");
  await assert.rejects(run.advance(), /the run is done/);
});

test("a rejected call and a script exception end the run as threw", async () => {
  const sb = new Sandbox({ module: await loadModule(), console: capture().console, asyncFunctions: { sleep: () => 0 } });
  const run = sb.begin(BODY, { ms: 1 });
  assert.throws(() => run.settle(999, { ok: true, value: 1 }), /no open call 999/);
  run.settle(run.calls[0].id, { ok: false, value: new RangeError("too long") });
  await run.advance();
  assert.equal(run.state, "threw");
  assert.equal(run.error?.message, "RangeError: too long");
  const sync = sb.begin("throw new TypeError('x')");
  assert.equal(sync.state, "threw");
  assert.equal(sb.begin("return 7").value, 7);
});

test("a sync host function's rejected promise throws at the call, as a sync throw does", async () => {
  const sb = new Sandbox({
    module: await loadModule(),
    functions: {
      later: (n: number) => (n < 0 ? Promise.reject(new RangeError(`bad ${n}`)) : Promise.resolve(n * 2)),
    },
  });
  // Caught by the script: the run goes on.
  const run = sb.begin("let e; try { later(-1) } catch (x) { e = x.name + ': ' + x.message } return [later(2), e]", {}, { start: false });
  await run.advance();
  assert.equal(run.state, "done");
  assert.deepEqual(run.value, [4, "RangeError: bad -1"]);
  // Not caught: the run throws it, as the script's own exception, and the sandbox stays usable.
  const uncaught = sb.begin("later(-2); return 1", {}, { start: false });
  await uncaught.advance();
  assert.equal(uncaught.state, "threw");
  assert.equal(uncaught.error?.message, "RangeError: bad -2");
  // runAsync takes the same path.
  assert.equal(await sb.runAsync("try { later(-3) } catch (x) { return x.message }"), "bad -3");
  assert.equal(sb.run("return 'usable'"), "usable");
});

test("a snapshotted run loads with the same open calls", async () => {
  const module = await loadModule();
  const first = new Sandbox({ module, console: capture().console, asyncFunctions: { sleep: () => 0 } });
  const snap = first.begin(BODY, { ms: 5 }).snapshot();
  first.dispose();
  const out = capture();
  const sandbox = new Sandbox({ module, console: out.console, asyncFunctions: { sleep: () => 0 } });
  const run = sandbox.loadSnapshot(snap);
  assert.equal(run.state, "idle");
  assert.deepEqual(run.calls.map((c) => [c.fn, c.args]), [["sleep", [5]]]);
  run.settle(run.calls[0].id, { ok: true, value: 1 });
  await run.advance();
  assert.equal(run.value, 2);
  assert.deepEqual(out.lines, ["after 1"]);
});

test("loadSnapshot refuses a snapshot that names host functions the sandbox lacks", async () => {
  const module = await loadModule();
  const first = new Sandbox({ module, console: capture().console, asyncFunctions: { sleep: () => 0 } });
  const snap = first.begin(BODY, { ms: 5 }).snapshot();
  first.dispose();
  const other = new Sandbox({ module });
  assert.throws(() => other.loadSnapshot(snap), /no host value or function sleep/);
  other.dispose();
});

test("begin names the script for stack traces", async () => {
  const sb = new Sandbox({ module: await loadModule() });
  const run = sb.begin("\nreturn new Error('x').stack;", {}, { filename: "sleep.js" });
  assert.match(String(run.value), /sleep\.js:2/);
});

test("dotted names make a namespace object; snapshots and loads name the call so", async () => {
  const module = await loadModule();
  const asyncFunctions = { "tools.sleep": () => 0, "tools.other": () => 0 };
  const sb = new Sandbox({ module, asyncFunctions });
  assert.equal(sb.run("return [typeof tools.sleep, tools.sleep.name, typeof tools.other]").join(), "function,sleep,function");
  const run = sb.begin("return await tools.sleep(3)");
  assert.deepEqual(run.calls.map((c) => c.fn), ["tools.sleep"]);
});

test("a host-driven run records a journal that replay runs", async () => {
  const module = await loadModule();
  const opts = { module, console: capture().console, deterministic: { startedAt: 1000, seed: 7 }, now: 5000, asyncFunctions: { "tools.get": () => 0 }, functions: { inc: (n: unknown) => (n as number) + 1 } };
  const code = `
    const [a, b] = await Promise.all([tools.get("a"), tools.get("b")]);
    const c = await tools.get(a + b);
    return [a, b, c, inc(1), Math.random(), Date.now()];
  `;
  const journal: JournalEntry[] = [];
  const sb = new Sandbox(opts);
  const run = sb.begin(code, {}, { journal });
  // Several results at once, in another order than the calls.
  const [ca, cb] = run.calls;
  run.settle(cb.id, { ok: true, value: "B" });
  run.settle(ca.id, { ok: true, value: "A" });
  await run.advance();
  run.settle(run.calls[0].id, { ok: true, value: run.calls[0].args[0] + "!" });
  await run.advance();
  assert.equal(run.state, "done");
  assert.deepEqual(journal.map((e) => e.type), ["run", "check", "async", "async", "check", "async", "sync", "end"]);
  const replayed = await new Sandbox(opts).replay(journal);
  assert.deepEqual(replayed, run.value);
  assert.deepEqual((run.value as unknown[]).slice(0, 4), ["A", "B", "AB!", 2]);
});

test("snapshotting a recorded run leaves its state alone: the journal still replays", async () => {
  const module = await loadModule();
  const opts = { module, frozenBuiltins: true, console: capture().console, deterministic: { startedAt: 1, seed: 1 }, now: 2, asyncFunctions: { "tools.get": () => 0 } };
  const journal: JournalEntry[] = [];
  const sb = new Sandbox(opts);
  const run = sb.begin("const a = await tools.get(1); return a + (await tools.get(2));", {}, { journal });
  const before = sb.canonicalHash();
  const snap = run.snapshot();
  assert.equal(sb.canonicalHash(), before);
  run.settle(run.calls[0].id, { ok: true, value: 10 });
  await run.advance();
  run.settle(run.calls[0].id, { ok: true, value: 5 });
  await run.advance();
  assert.equal(run.value, 15);
  assert.equal(await new Sandbox(opts).replay(journal), 15);
  // And the snapshot continues elsewhere.
  const again = new Sandbox(opts).loadSnapshot(snap);
  again.settle(again.calls[0].id, { ok: true, value: 1 });
  await again.advance();
  again.settle(again.calls[0].id, { ok: true, value: 2 });
  await again.advance();
  assert.equal(again.value, 3);
});

// ---- 0331: a sync host function's error carries the call site's stack -----------------

test("a sync host function's error has the stack of its call: caught, uncaught, in every kind of run", async () => {
  const module = await loadModule();
  const sb = new Sandbox({
    module,
    functions: {
      image: (url: string) => {
        if (url.startsWith("https:")) throw new TypeError("remote image URLs are not supported");
        if (url === "big") throw Object.assign(new RangeError("too big"), { code: "E_SIZE", limit: 10 });
        return 1;
      },
    },
    asyncFunctions: { fetchIt: (u: string) => Promise.reject(new TypeError(`no ${u}`)) },
  });
  const opts = { filename: "codemode.js" };
  const stack = (line: number, col: number) => `    at f (codemode.js:2:8)\n    at <eval> (codemode.js:${line}:${col})\n`;
  const caught = 'function f(u) {\n  image(u);\n}\ntry { f("https://x/y.png") } catch (e) { return [e.name, e.message, e.stack] }';
  const uncaught = 'function f(u) {\n  image(u);\n}\nf("https://x/y.png");';
  const want = ["TypeError", "remote image URLs are not supported", stack(4, 8)];
  const threw = (e: unknown) => {
    assert.ok(e instanceof SandboxError && e.kind === "threw", String(e));
    const v = e.value as Error;
    assert.deepEqual([v.name, v.message, v.stack], ["TypeError", "remote image URLs are not supported", stack(4, 2)]);
    return true;
  };
  // run
  assert.deepEqual(sb.run(caught, {}, opts), want);
  assert.throws(() => sb.run(uncaught, {}, opts), threw);
  // runAsync
  assert.deepEqual(await sb.runAsync(caught, {}, opts), want);
  await assert.rejects(sb.runAsync(uncaught, {}, opts), threw);
  // A host-driven run: begin and advance.
  const r1 = sb.begin(caught, {}, { ...opts, start: false });
  await r1.advance();
  assert.deepEqual([r1.state, r1.value], ["done", want]);
  const r2 = sb.begin(uncaught, {}, { ...opts, start: false });
  await r2.advance();
  assert.equal(r2.state, "threw");
  assert.equal(r2.error?.message, "TypeError: remote image URLs are not supported");
  assert.equal((r2.error!.value as Error).stack, stack(4, 2));
  const r3 = sb.begin(uncaught, {}, opts);
  assert.equal(r3.state, "threw");
  assert.equal((r3.error!.value as Error).stack, stack(4, 2));
  // The kind and the host error's own properties stay (D3592).
  assert.deepEqual(
    sb.run('function f(u) {\n  image(u);\n}\ntry { f("big") } catch (e) { return [e instanceof RangeError, e.code, e.limit, Object.keys(e), e.stack] }', {}, opts),
    [true, "E_SIZE", 10, ["code", "limit"], stack(4, 8)],
  );
  // Error.prepareStackTrace applies, as to the script's own errors.
  assert.equal(
    sb.run('Error.prepareStackTrace = (e, s) => s.map((c) => c.getFunctionName() + ":" + c.getLineNumber()).join();\nfunction f(u) {\n  image(u);\n}\ntry { f("https://x") } catch (e) { return e.stack } finally { Error.prepareStackTrace = undefined }', {}, opts),
    "f:3,<eval>:5",
  );
  // An async function's rejection stays without a stack.
  assert.deepEqual(await sb.runAsync('try { await fetchIt("a") } catch (e) { return [e.message, e.stack] }'), ["no a", undefined]);
  sb.dispose();
});
