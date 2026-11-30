// The package's core entry point (`@earendil-works/djs/core`, D3940): the whole Sandbox API
// without the module djs ships. Nothing here imports `#module`, so a bundle of a host that
// brings its own compiled module (a worker the host hands a `WebAssembly.Module`, a
// Worker that never runs a sandbox itself) carries neither the embedded module nor, in
// workerd, wasm/djs.wasm. Pass the module: `Sandbox.create({ module })`, `new Sandbox({
// module })`, or `loadModule(location)` for a file or URL.

export * from "./sandbox.ts";
