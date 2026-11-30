// The host environment, as far as the package reads it, and the repository's default module.

/**
 * `$name` of the host's environment (node, Bun, Deno), or undefined where there is none or
 * the host may not read it: Deno without `--allow-env` would prompt or throw.
 */
export function envVar(name: string): string | undefined {
  const g = globalThis as {
    Deno?: { env: { get(n: string): string | undefined }; permissions: { querySync?(d: { name: string; variable: string }): { state: string } } };
    process?: { env?: Record<string, string | undefined> };
  };
  try {
    if (g.Deno !== undefined) {
      return g.Deno.permissions.querySync?.({ name: "env", variable: name }).state === "granted" ? g.Deno.env.get(name) : undefined;
    }
    return g.process?.env?.[name];
  } catch {
    return undefined;
  }
}

/**
 * The default location of djs-wasm in the repository: `$DJS_WASM`, else, running from the
 * repository's sources (js/src/*.ts), the `wasm` profile build. The package's entry point
 * does not use it: its default is the module embedded in the package (D3930).
 */
export function defaultWasmPath(): string | URL {
  const env = envVar("DJS_WASM");
  if (env !== undefined) return env;
  // Not `new URL("…", import.meta.url)` literally: bundlers take that for an asset of the
  // package, and the built package has no repository around it.
  const here = import.meta.url;
  if (here.endsWith(".ts")) return new URL("../../target/wasm32-unknown-unknown/wasm/djs_wasm.wasm", here);
  throw new Error("no default djs-wasm module: pass a location or set $DJS_WASM");
}
