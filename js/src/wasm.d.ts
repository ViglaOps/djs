// A `.wasm` import as workerd bundlers (Wrangler) resolve it: the compiled module.
declare module "*.wasm" {
  const module: WebAssembly.Module;
  export default module;
}
