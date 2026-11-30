// The package's module where it has no file of its own (`#module`'s default, D3930): the
// shipped djs.wasm, gzipped, as base64 in this file, so that any bundler carries it along
// with the code. scripts/npm-pack.sh writes the data into the built file; in the
// repository it is empty and the module is the repository's build.

import { loadModule } from "./sandbox.ts";

const GZIP_BASE64: string = "";

/** Compiles the embedded module (~20 ms: base64, gunzip, compile). */
export function compiledModule(): Promise<WebAssembly.Module> {
  return GZIP_BASE64 === "" ? loadModule() : compileGzipped(GZIP_BASE64);
}

/** Compiles a module from its gzipped bytes as base64. */
export async function compileGzipped(base64: string): Promise<WebAssembly.Module> {
  const fromBase64 = (Uint8Array as { fromBase64?(s: string): Uint8Array<ArrayBuffer> }).fromBase64;
  let gz: Uint8Array<ArrayBuffer>;
  if (fromBase64 !== undefined) {
    gz = fromBase64(base64);
  } else {
    const s = atob(base64);
    gz = new Uint8Array(s.length);
    for (let i = 0; i < s.length; i++) gz[i] = s.charCodeAt(i);
  }
  return WebAssembly.compile(await gunzip(gz));
}

/**
 * Inflates gzipped bytes: with node's zlib where node has it (4 ms for the module, where
 * a fresh process takes 15 ms through the web streams; asked for at run time, so no
 * bundler sees an import), else with a `DecompressionStream` (Bun's is the faster one).
 */
async function gunzip(gz: Uint8Array<ArrayBuffer>): Promise<BufferSource> {
  const g = globalThis as { Bun?: unknown; process?: { getBuiltinModule?(id: string): unknown } };
  const zlib = g.Bun === undefined ? (g.process?.getBuiltinModule?.("node:zlib") as { gunzipSync(b: Uint8Array): Uint8Array<ArrayBuffer> } | undefined) : undefined;
  if (zlib !== undefined) return zlib.gunzipSync(gz);
  return new Response(new Blob([gz]).stream().pipeThrough(new DecompressionStream("gzip"))).arrayBuffer();
}
