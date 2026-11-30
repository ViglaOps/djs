// The smoke test in workerd (scripts/npm-test.sh bundlers): Wrangler bundles it with the
// package's `workerd` module, and `wrangler dev` serves it (js/pkg-test/workerd-dev.js).
import { smoke } from "../smoke.js";

export default {
  async fetch() {
    try {
      const lines = await smoke();
      return new Response(lines.map((l) => `ok - ${l}\n`).join("") + "smoke: passed\n");
    } catch (e) {
      return new Response(`smoke failed: ${e?.stack ?? e}\n`, { status: 500 });
    }
  },
};
