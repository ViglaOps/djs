// Runs the smoke test in workerd: `wrangler dev` serves js/pkg-test/workerd on a free port
// on localhost, one request runs the test, and the result is printed.
//   node workerd-dev.js DIR      (DIR: the Worker's directory, with its wrangler.toml)
// Needs the `wrangler` package (scripts/npm-test.sh bundlers installs it).
import { spawn } from "node:child_process";
import { createServer } from "node:net";

const dir = process.argv[2];
const port = await new Promise((resolve) => {
  const s = createServer().listen(0, "127.0.0.1", () => {
    const { port } = s.address();
    s.close(() => resolve(port));
  });
});
const dev = spawn("npx", ["wrangler", "dev", "--ip", "127.0.0.1", "--port", String(port), "--log-level", "warn"], {
  cwd: dir,
  env: { ...process.env, WRANGLER_SEND_METRICS: "false" },
  stdio: ["ignore", "inherit", "inherit"],
  detached: true,
});
let failed = true;
try {
  const deadline = Date.now() + 120_000;
  for (;;) {
    if (dev.exitCode !== null) throw new Error(`wrangler dev exited with ${dev.exitCode}`);
    const r = await fetch(`http://127.0.0.1:${port}/`).catch(() => null);
    if (r !== null) {
      const body = await r.text();
      process.stdout.write(body);
      if (!r.ok || !body.endsWith("smoke: passed\n")) throw new Error(`HTTP ${r.status}`);
      console.log("smoke (workerd): passed");
      failed = false;
      break;
    }
    if (Date.now() > deadline) throw new Error("wrangler dev did not answer within 120 s");
    await new Promise((r) => setTimeout(r, 500));
  }
} catch (e) {
  console.error(`smoke (workerd): ${e.message}`);
} finally {
  // npx and wrangler and workerd: the whole process group.
  try {
    process.kill(-dev.pid, "SIGTERM");
  } catch {}
}
process.exit(failed ? 1 : 0);
