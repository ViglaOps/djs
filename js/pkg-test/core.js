// The core entry point from a bundle (scripts/npm-test.sh esbuild): the Sandbox API with a
// module the host brings, here the package's wasm/djs.wasm read by the test, not by djs.
import { Sandbox, loadModule } from "@earendil-works/djs/core";

const module = await loadModule(process.argv[2]);
const sb = await Sandbox.create({ module });
if (sb.run("return 6 * 7") !== 42) throw new Error("core: wrong result");
let refused = false;
try {
  await Sandbox.create();
} catch {
  refused = true; // no default module in core
}
if (!refused) throw new Error("core: Sandbox.create() without a module should fail");
console.log("ok - core: a run with the host's module; no default module");
