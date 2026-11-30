// The package's entry point (`@earendil-works/djs`): the Sandbox API with the module djs
// ships as its default, from `#module` (D3930): embedded in the package's code, or in
// workerd the package's wasm/djs.wasm as Wrangler compiles it. Either way no bundler needs
// to know about the module, and no host has to place it.

import { Sandbox as Base, loadModule as load } from "./sandbox.ts";
import { compiledModule } from "#module";

export * from "./sandbox.ts";

let pending: Promise<WebAssembly.Module> | undefined;
let ready: WebAssembly.Module | undefined;

/** The package's module, compiled once per process. */
function packageModule(): Promise<WebAssembly.Module> {
  if (pending === undefined) {
    const p = compiledModule();
    pending = p;
    p.then(
      (m) => (ready = m),
      () => (pending = undefined),
    );
  }
  return pending;
}

/**
 * Compiles djs-wasm once and caches it: without a location the package's module, else the
 * module at `location` (a path or a URL, once per location).
 */
export function loadModule(location?: string | URL): Promise<WebAssembly.Module> {
  return location === undefined ? packageModule() : load(location);
}

/** The Sandbox, with the package's module as the default. */
export class Sandbox extends Base {
  static override defaultModule(): Promise<WebAssembly.Module> {
    return packageModule();
  }

  static override compiledDefaultModule(): WebAssembly.Module | undefined {
    return ready;
  }
}
