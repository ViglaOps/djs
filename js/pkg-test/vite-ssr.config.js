// Vite's server-side bundle of the smoke test, the package bundled in (scripts/npm-test.sh
// bundlers): bundles/vite-ssr.mjs, for node.
export default {
  logLevel: "warn",
  ssr: { noExternal: true },
  build: { ssr: "main.js", outDir: "bundles", emptyOutDir: false, target: "esnext", rollupOptions: { output: { entryFileNames: "vite-ssr.mjs" } } },
};
