"djs-dump";
$djs.k(async function (ms, step, t0, results, $djs_i1) {
results.push(await $djs.k(async function (label) {
const r = await $djs.resume(2, "tools.sleep", [30], {"due":1795454921355});
return label + ": " + r;
}, step)("first"));
for (const label of $djs_i1) {
  results.push(await step(label, ms));
}
console.log("done after", Date.now() - t0 >= 2 * ms ? "at least" : "less than", 2 * ms, "ms:", results.join(", "));
return results;
}, $djs.source("sleep.js", "4cef7e51", "ms"), 1, 118)(30, async function step(label, ms) {
  console.log(label, "sleeps", ms, "ms");
  const r = await tools.sleep(ms);
  return label + ": " + r;
}, 1795454921307, [], ["second"].values());
