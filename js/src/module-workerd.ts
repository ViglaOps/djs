// The package's module in workerd (Cloudflare Workers; `#module`'s `workerd` condition,
// D3930): Workers do not compile wasm from bytes at run time, and Wrangler turns an imported
// `.wasm` file into a compiled module.

import module from "../wasm/djs.wasm";

/** The compiled module, as Wrangler bundles it. */
export function compiledModule(): Promise<WebAssembly.Module> {
  return Promise.resolve(module);
}
