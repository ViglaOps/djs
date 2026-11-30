# Board

Owned by the coordinator. Status of all issues; details are in `issues/`.

## In progress

| issue | title | agent | worktree |
| --- | --- | --- | --- |
| 0271 | A smaller base image: idle at QuickJS parity (waiting on the owner: families) | pstart | parked |
| 0293 | Outlines: a file's declarations without its code (prototype on the branch; parked by the owner: MCP .d.ts comes from schemas in pi) | coordinator | parked, branch issue/0293-declarations |

## Open (ready)

| issue | title | depends-on | touches |
| --- | --- | --- | --- |
| 0250 | Cheaper instance resets: copy back only what a call changed (Gondolin: reset ~4 µs of a ~38 µs hook call) | 0249 | djs-core heap/interp/vm, djs-embed |

## Open (blocked on dependencies)

| issue | title | depends-on |
| --- | --- | --- |
| - | 0326 follow-ups: `while (r.exec(s))` 6.6x qjs, matchAll 11x (~400 ns vs 60 per tiny match; 3-property match array in one step -10% for +188 B); replaceAll one-unit matches 7x qjs (in-place search -18% for +83 B) | ready |
| - | 0325 follow-ups: `CodeBuf::grow_insns` (~190 B raw); huge join to OOM 5 s (bulk append +81 B); budget_allowance_gzip still 5,954 (owner: lower?) | ready |
| - | 0328 follow-ups: Vite dev server untested; Vite >500 kB chunk warning; decisions-index entries for D3840-D3930 | ready |
| - | pi review follow-ups (0319/0320/0322): GC not interruptible mid-mark (50-170 ms on 3e7 elements); tier-0 inline string ops overshoot; UTF-16 search not windowed; vm_fuel_used u32; per-step rates unchecked; replace(/re/g) quadratic under slicing; match(/g) 200 ns/match; normalize 1 us/char; join of numbers +16% | ready |
| - | 0297 follow-ups: docs/host.md's measured tables use removed exports (re-measure); docs/decisions-index.md lacks D3640-D3645 (and later); test262 no-unicode/no-modules groups gone with test262-slim.toml (no leg builds the runner without those features) | ready |
| - | 0270 sweep routes (wasm instr/op vs QuickJS 2026, main ~9ab27ba5): strings: replace("TODO","DONE") 4.2x (recheck after 0269), localeCompare 2.8x (sort with it 2.7x), startsWith+endsWith 2.1x, template 1.6x, string </===  1.4-1.5x; regexp/JSON: match(/^([^:]+):(\d+):/) 3.3x, replace(/\s+/g) 2.5x, JSON.parse 5-key object 1.36x; call/IC items sent to pcall (0268) | ready (pgc after 0273, pscan after 0272) |
| - | Parked: EACH return in run_hot (0272, D3431: slows the loop); flatMap 5.7x, Array.from({length},fn) 1.9x (0270 follow-ups) | ready if wanted |
| - | Next quiet re-record (load < 4): engines/ops/bridge records (0279 values kept in 0284), with the lengthened Object.entries/fromEntries ops case (work/scratch/0279/ops-entries.patch) | ready, needs a quiet machine |
| - | Ratios vs QuickJS 2026 -O2 (slope.py --qjs2) are 15-35% stricter than vs quickjs-wasi: refresh the --qjs ratios quoted in D3530 and 0276-0282; remaining: startsWith 1.69, own/class getter 1.82/1.71, o.missing 1.70, typed-array length 1.48, number formatting 1.13-1.21 (0286 follow-ups) | ready |
| - | GC nursery with a holder write barrier (D3294: heavy -13% memory; barrier-less version +5-9% CPU); test262 under gc-stress as a (nightly?) leg (0258 scratch patch) | owner (design) |
| - | status.py should record the commit of the measured engine sources, not HEAD (0223) | ready |
| - | Data segment coded with lzrc (-5.8 KB gz, +3 ms first instance, every host must restore data): shelved (0225) | - |
| - | Date regexp {n} analysis (~6% more compile instructions than 2026-11-01) (0224) | ready |
| - | djs-bench size probe (tests/bench/size) fails in the shipped build env (E0152 duplicate lang item, likely build-std D3090): fix or drop; stress leg on the unchecked wasm module would need a matching native driver (0226) | ready |
| - | First npm publish: confirm MIT copyright holder and homepage, create the `npm` GitHub environment with reviewers, trusted publishing or NPM_TOKEN, push tag v0.1.0 | owner |
| - | Memory follow-ups (0234): survivor mark for big strings (format change), slice detach in minor GCs, base image 182 KB vs QuickJS ~130 KB realm, GC side tables vs dlmalloc's first segment, shadow stack/static data padding | ready |
| - | Regexp follow-ups (0233): literal runs as one node (distinct-pattern compile 2x QuickJS), replace 1.14x | ready |
| - | Per-op gaps vs best QuickJS (0229): trim 2.8, padStart/End 2.5, Object.entries+fromEntries 2.3, Math.floor 2.2, slice 1.9, sort cmp 1.9, Map.set 1.8, toFixed 1.8, toLowerCase/String(i) 1.7; wasm/* sizes in status.tsv stale (status.py size); compare monty snapshots on the page; comparator sort 1.6x (n_call frame + native re-entry); builtins re-intern string-literal keys (Get(o, "length")) on every call; run_hot is sensitive to any code change (4-6% on loops): understand before adding arms (0230b, 0231) | ready |
| - | Fuel follow-ups (0289): cached-hash Map/Set/atom lookups with long keys uncharged; owed work under GC stress not slice-exact; confirm the wall-clock table in wasm; split('') 20x tight loop per fuel (50 ns per piece) | ready |
| - | No djs-core unit test checks builtin (native) frame names in traces; only the difftest errors cases caught a regression (0290) | ready |
| - | new Error 30k vs 18.7k (CaptureStack converts frame names to Rust strings); derived class construct 1.2-1.6x (super_call opcode) (0236) | ready |
| - | Embedding follow-ups (0240-0248): module code accepts HTML-like comments; host-function Throws have no stack; Step::Wait reports async calls only when the VM waits; import() loads are not fuel-metered; minor GCs walk the whole sealed snapshot region (12% of a 64 KiB body call; a card table would also let reset copy only what changed); non-ASCII TextEncoder.encode ~5x node; publishing djs-embed to crates.io needs builtins/gen and djs-libm sources inside the packaged crates | ready |
| - | Guide site layout has no responsive breakpoints: below ~1100 px the page scrolls sideways (hide the TOC column, then the sidebar) (0317) | ready |
| - | Bridge follow-ups (0238, 0316): the VM's side of a sync host call (~0.6 of ~1.9 us: describe_call Vec, vm_run re-entry, one export for record+result); uninitialized string/bytes reservations (zeroing + fresh pages now dominate large strings); Math.max ratio 1.08 -> 1.79 vs QuickJS (noise or regression?); lazily read tool results (host buffer read on demand; ties to result buffers); size budget has 383 B left | ready |
| - | One djs-prelude build script per target dir (~20 fresh executables per core change): fewer cargo configs or a base image without that build script | owner (design) |
| - | macOS Developer Tools for the agent host app (first-exec notarization checks, 30-80 s per new binary) | owner (GUI) |
| - | 0295 follow-ups: vm_define on a frozen object returns 0; DOMException run error message "Error" (2 vs 3 slots); pi's "stalled" case left to the host | ready |
| - | 0294 follow-ups: re-record stale status.tsv rows (startup, heap, bounds, pi bench, engines, bridge) on a quiet machine; untrack scripts/__pycache__/*.pyc | ready |
| - | Durable code mode follow-ups (0291/0292): import() of host modules (engine hook, size), read-only import bindings, imports after the first statement, StepOptions for runAsync/tasks, per-function JSON boundary | ready |
| - | Snapshot follow-ups (0302-0304): positional class constants left (iterator kinds, RegExp/Proxy/TextCodec flags, typed array kinds, frame header, resource kinds, module trap ops); IteratorHelper slot 0 duplicates the header kind; the types section is most of a small snapshot (share the schema per build: owner/format); `djs resume --explain`; live.js browser test; a snapshot-cost table for engines.md and re-recorded engines/* numbers; corpus provenance comments + frame-pin regen; an elastic retry in the snapshot loader (-64 KiB per instance) | ready |
| - | 0305-0308 follow-ups: the elastic stack protocol may be dead (every module has 128 KiB); canonical hash of a loaded VM differs from the original's (layout) and re-snapshotting a loaded run is not always byte-identical (h002: +1 string): load+snapshot should be idempotent; decisions-index 'Not yet sorted' (~560 entries) into topics; codemode-feature-usage.md, bloat-audit and size-vs-quickjs cite removed things | ready |
| - | 0310/0311 follow-ups: snapshot panel at phone width; Copy/Link need navigator.clipboard (https/localhost); 'halfway through' wording is an operand-stack heuristic (calls, for-of) | ready |
| - | 0314 follow-ups: benchmarks download-size table predates snapshots in the shipped module (re-record `status.py engines`, quiet machine); rust-api Costs and pi.md figures hand-typed (status.py keys); stale code comments (prepare_prefix in vm/mod.rs, KeyedHasher 128-bit in heap/string.rs); djs-cli usage text lacks --bind/snapshot flags/--debugger/--frozen/--tools, help texts mention decision IDs; `djs run --body` host-module imports unbound (unverified) | ready |
| - | 0312 follow-ups: re-record the QuickJS (Bellard) rows (build changed: stack check, malloc_usable_size; `status.py engines --engines quickjs`) on a quiet machine; Psychoscript rejects a self-chaining promise loop at once with 'can never settle' (upstream?); a djs-only traps.ts smoke leg if wanted; size chart has no tarball panel (0313) | ready |
| - | Vec push_out/with_capacity in bloat's files (~1 KB); scratch buffers for Vec drops (few KB) | 0151 L3 |

## Done

| issue | title | merged |
| --- | --- | --- |
| 0331 | A sync host function's error carries the call site's stack (pi; D3960, size ceiling +40 B) | adf9d969..d384bb1f (coordinator) |
| 0330 | A sync host function's rejected promise throws at the call (pi; D3950) | 6220e455 (coordinator) |
| 0329 | `@earendil-works/djs/core`: the API without the embedded module (pi; D3940) | 74564bd5 (coordinator) |
| 0328 | The default module bundles with no host setup: `#module` (embedded gz+base64; workerd CompiledWasm); bundler legs (esbuild in the gate; bun/rolldown/vite/wrangler in publish.yml) (D3930) | 3d054e7e (pbundle) |
| 0327 | SandboxError kind `stalled`; syntax errors carry `line`/`column` (pi; D3920) | 62aa2a41 (coordinator) |
| 0326 | Global regexp ops: replace linear under slicing (16.3 s -> 178 ms, 0.19x qjs), `%RegExpMatchesRaw` for match/replace(fn) (0.79x / 1.17x qjs); sort_by via try_sort_indexes -880 B; 500,868 B gz (D3910) | b6d502ed (pbuild) |
| 0325 | 0322's size won back: 502,170 -> 501,066 B gz (-1,104; arena builder `heap::build`, normalize streaming, snapshot strings from the heap; join 15-58% faster) (D3900) | 188db41a (pbuild) |
| 0322 | No builtin traps on a huge output (`buf::Grow` bounded by the heap's room; probe test; snapshot refuses cleanly) (D3890, owner D3891 +1,346 B) | 81901388 (ptrap) |
| 0320 | Host interrupt: `env.djs_interrupt` import (ABI 18), Sandbox `interrupt` option, djs-embed `Limits::interrupt`; stops in 0.07-0.27 ms (D3880, owner D3881 +407 B) | 81e61804 (pstop) |
| 0319 | Long builtins stop at the run's fuel budget (`vm_run(vm, fuel, left)`, ABI 17; calibrated per-step charges; D3860, owner D3861 +920 B) | 13de7752 (pstop) |
| 0324 | `performance.now()` / `timeOrigin` (pi compatibility; D3840) | a7381106 (pperf) |
| 0318 | Huge strings: split/replace never trap (room-bounded buffers), host reads pointers unsigned, split('') fails fast (11.6 s -> 94 ms) | c3df7e93 (ptrap) |
| 0323 | `sandbox.buildHash`: the engine build hash, public (pi) | 3508e3aa (coordinator) |
| 0321 | `run.takeDeliveries()` drains a deterministic run's recorded deliveries (pi) | 91c36953 (pdeliv) |
| 0317 | Benchmarks page: wide tables fit the text column (tighter padding, short engine headers) | 4536b7f7 (coordinator) |
| 0316 | Strings and bytes across the bridge at memcpy speed (Buffer.write at their width, wire tag 0x13 Latin-1, vm_bytes_reserve, ABI 16); cheaper sync host calls (1,000 calls 3.36 -> 1.94 ms) | 37b59f48 (coordinator; D3770) |
| 0315 | Benchmarks page: runaway-scripts table with outcome icons and footnotes; download-size chart from npm tarball and unpacked size | 9ad47e63 (coordinator) |
| 0314 | Guide cleanup: 1-3 word sidebar titles, pages checked against the code, ~25% less prose, snapshot example region fixed | 1459dfc2 (coordinator + 9 page agents + 2 reviewers) |
| 0313 | Psychoscript memory from V8 heap deltas (separate pass: forced gc() doubles timings); npm tarball sizes for every npm engine | 69287e1d (agent ppsycho; D3764; status.py tarballs; Psychoscript 3.50x djs memory over the set) |
| 0312 | Psychoscript in the engine benchmarks; runaway-script outcomes for every engine (traps.ts) | f9c3de7f (agent ppsycho; D3762, D3763; status.py --engines a,b records one engine; QuickJS release build: stack check and malloc_usable_size fixed) |
| 0311 | Snapshots in the docs: Snapshot tab (JS-terms view, hover identity, layers, bytes), copy/download/link, restore box, page rewritten | 0dbb275c (agent pview2; D3761; tabs Output/Bytecode/Memory/Snapshot; docs-live stub-DOM test) |
| 0310 | Inspecting a snapshot: what suspended, in JavaScript terms (describe, --json, inspectSnapshot) | 706d2a64 (agent pview2; D3760; ABI 15; feature `inspect` off the shipped module; parameter names in debug info; shipped +102 B gz) |
| 0309 | One meaning per word: images and snapshots | a5c3aa1d (agent pname; D3756; guide snapshots.md (run) / images.md; base image; djs-embed Image (Gondolin renames listed in the issue)) |
| 0308 | Docs and tooling cleanup after the dump removal | 9de44719 (agent pclean; D3753-D3755; docs/cli.md, docs/host.md folded into the guide; dump research deleted; decisions index pruned; unsafe-heap difftest leg 38 -> 0.7 CPU-s) |
| 0307 | Shipped-module trims; legacy decorators gone | ca3fcd14 (agent pclean; D3750-D3752; ABI 14; 509,843 -> 498,108 B gz; describe/callSite docs-only; strip-types feature) |
| 0306 | One run driver; determinism as the snapshot fallback (Run.deliveries, begin({deliveries}), diverged) | fedf4616 (agent pclean; D3745-D3747; ABI 13; re-run equivalence on 1,164 harvest idle points) |
| 0305 | Lazy compilation and the dump removal's dead code removed | adbec3a1 (agent pclean; D3740-D3744; ABI 12; registry without ids; test262 leg 174 -> 89 CPU-s; the test-only fast_step tier stays (D3741: raw-image equality needs it)) |
| 0304 | Continuation dumps removed; snapshots the only persistence format | 644b850c (agent psnap; D3730-D3734; -62.6k lines; shipped module 785,187 -> 510,652 B gz, ceiling 511,676; ABI 11; guide persistence.md) |
| 0303 | Snapshots for hosts: Sandbox API, pi's setup, CLI/REPL, docs pauses, sleep-snapshot example | a87745f2 (agent psnap; D3720-D3723; ABI 10; host-mode snapshots name host values at any depth) |
| 0302 | Named records for builtin closure kinds and state constants | 9d6dad60 (agent psnap; D3710-D3713; 34 record kinds; full-only gate leg snapshot perturbation) |
| 0301 | Logical snapshots on main: one slot table, import validation, gate leg, frame bytecode pin | f8ac7387 (agent psnap; D3700-D3705) |
| 0300 | Heap snapshots revisited (2): logical snapshot prototype keyed by named bytecode | 027e32ad (agent psnap; doc only, engine on branch issue/0300-logical-snapshots; 1,164/1,164 harvest idle points, 2.7 KB zstd vs dump 3.4 KB, export 50 µs vs 492 µs, 3.1k lines/+60 KB gz vs dumper 24.5k/270 KB; owner decision pending) |
| 0299 | Heap snapshots revisited (1): psychoscript analysis; bytecode/schema stability over 196 merges | d258225a (agent psnapr; docs/heap-snapshots-revisited.md §1-2: awaiting functions' named bytecode changed at 6/195 merges (1/95 since 0200); psychoscript 3.6 KB zstd median vs plain dump 2.8 KB) |
| 0298 | The dumper's size: same dumps, far less code | 4e9735f4..8636abd6 (agent pdiet; 4 merges; D3660 optimize(size) on dump code; dumper 334.6 -> ~270 KB gz, module 698,440 B gz; dump instructions +6% native; B items declined by the owner) |
| 0297 | Remove everything that exists for backwards compatibility | b141172f..e22ce519 (agent pcompat; 8 merges; D3640-D3645: ABI 9, build-hash images, no slim build, no js/pi, dumps under D024 until declared stable, registry without tombstones, retired-design docs deleted; 767,573 -> 750,859 B gz before 0298) |
| 0297 | missingMember's TypeError stack showed the Sandbox's Proxy trap frame: the reader takes an error's own `stack` first | 54e4a8a5 (agent pns; D3624; no size change; follow-up: compile the helper under its own name) |
| 0296 | Sandbox for pi, part 2: cyclic/unreadable arguments throw at the call, read-only host globals, Error name/message coercion, null-prototype namespaces | 4796e5f1 (agent pns; D3620-D3623; +63 B gz; follow-up: sync/async redefinition of a read-only global keeps the old function) |
| 0295 | Sandbox for pi on djs: thrown errors and console values as data, frozen ordered namespaces, aliases, missingMember, run ends with its body (dropped calls), per-function JSON boundary, maxFuel across steps | 90886057 (agent pns; D3610-D3614; vm_define freeze flag +39 B gz) |
| 0294 | One wasm module with the dumper, one package entry point, npm 0.2.0 (owner) | 00272df1 (agent pone; D3600-D3602; 432,882 -> 767,573 B gz (+77%, owner); ABI 8; packed at work/scratch/pi-pack; not tagged/published) |
| 0292 | Code mode bodies import host modules: named, namespace, default imports bound by a lazy resolver; dumps name them by identity | 44d44420 (agent pdurable; D3597; import() of host modules still rejects (size); +49 B gz, 17 B under the ceiling) |
| 0291 | Host-driven runs for durable code mode: jsonBoundary, RunExit, bounded/abortable/yielding steps, host error data, `values`; dumps an exception to D024 | 035cb8cc (agent pdurable; D3592-D3596; golden host dumps; pi prototype on pi-mono-djs uses it) |
| 0289 | Builtins charge fuel for the work they do (GitHub #3) | 0702f0e0 (agent pidle; D3590, D3591 (owner: allowance +1 KB); work counter in the heap; worst 1M-fuel slice 128 s -> ~43 ms native; +1,163 B gz, slim +617 B) |
| 0290 | Trace frames named by own `name`; continuations by their origin (GitHub PR #2, rt2zz co-author) | ffe07762 (agent pcall; D3580; lazy-name functions skip the lookup: new Error in 5 frames 37.5k->37.7k; computed/symbol method names shown; -105 B gz) |
| 0288 | for-of over strings out of line, last step finished once | cdd82d1f (agent pidle; D3570; ASCII 22.3k->17.9k (QuickJS 2026 13.2k); +301 B gz; ~294 B of the owner allowance left) |
| 0286 | @fast/@rust calls inside the tier-0 loop; primitive methods from the slot | 584968e1 (agent pcall; D3550, D3551, COMPAT 13; builtin calls -55 instr, trim 1.14->1.04x QuickJS 2026, all 16 workloads -0.2..-6.1%; +403 B gz; slope.py --qjs2) |
| 0287 | One-unit ASCII string cache (for-of over strings parked) | dcf889b8 (agent pidle; D3560, COMPAT 12; s[i] 1.9k->1.5k, split('') -16%; most short-string ops already below QuickJS in instructions; +187 B gz) |
| 0284 | Refresh of size/speed/startup/pi records after 0280-0282 (engines/ops/bridge kept from 0279: load) | e64d552d (agent pstart) |
| 0285 | Fast keyed hash (owner: no strong flood resistance) | b1c5e9c9 (agent pgc; D3540, COMPAT 11; Map/Set/o[k]/JSON keys -4..-10%, json -2%, compile -1.3%; -117 B gz) |
| 0282 | Fast builtin getters (Map/Set size, typed-array length/byteLength/byteOffset) in the loop; typed arrays in named-key caches | fe9ac03c (agent pcall; D3530, D3531, COMPAT 10; m.size 4.7x->0.89x QJS; loop/step string-key interning equivalence fixed; +515 B gz) |
| 0283 | Builtin families list for the owner (work/research/0283/families.md) | 9e981724 (agent pstart; packages A/B/C; B = idle 320 KiB, ~-35 KB gz, pi-safe with an Int8Array stub) |
| 0280 | D020 budget +2 KB (owner); construct path and object rest landed | 852e4a12 (agent pidle; D3510-D3512; new C() 2.66k->2.11k, derived 8.04k->4.34k, object rest 48.8k->13.3k; +1,017 B gz) |
| 0281 | Regexp lastIndex inserted directly (state reuse measured, dropped: a Heap field costs ~300 B gz) | 27bb1fa3 (agent pscan; D3520, D3521; test -6%, match -2.5%; -11 B gz) |
| 0279 | Re-recorded published numbers after the push (load < 4) | f8dae01d (agent pstart; D3500; run time 1.38x faster than QuickJS, memory 1.12x QuickJS, new VM 0.07 ms, idle = QuickJS-NG) |
| 0276 | Absent-key and accessor caches, typeof/string ===/< in the loop | 3482d0fe (agent pcall; D3470-D3472; o.missing 3.4x->0.89x QJS, typeof s 0.62x, s==="x" 0.27x, s<t 1.04x; props +1.5%; -118 B gz) |
| 0278 | for-in enumerable keys only, no re-intern (object rest parked) | 27c8a9a4 (agent pidle; D3490, D3491; for-in 5 keys 20.5k->13.2k, array 60.5k->29.9k; -50 B gz) |
| 0275 | Regexp match/replace shortcuts, pristine check from the latch, small JSON.parse | 005f87b4 (agent pscan; D3460-D3463; match 37.7k->18.6k instr, replace /g -33%, JSON.parse small -4..-9%; text -3.8%, heavy -1.8%; +113 B gz) |
| 0277 | localeCompare in place, short concat/templates | e6ffd8f4 (agent pgc; D3480-D3482; localeCompare 7,250->1,990 instr (QJS 3,730), sort with it 2.3x faster; -8 B gz) |
| 0270 | Sweep of everyday ops; Map/Set drain, new Set/Map, Date.parse (construct path parked) | 93aadaf7 (agent pidle; D3410-D3412; [...new Set(arr)] 192k->39k, new Map(pairs) 126k->21k, Date.parse 8.3k->4.4k; +817 B gz, slim ceiling +260) |
| 0273 | test262 under GC stress as a full-only gate leg | 8e129b63 (agent pgc; D3440; 38,836 tests x2 modes, no findings) |
| 0269 | String costs: rope copies, replace/replaceAll, slices, string keys, substr; join regression fixed | 601b4918 (agent pgc; D3400-D3406; replace 3.4x->1.2x, o[k] 2.9x->0.93x QJS (with 0268); pi output case 7,488->5,120 KiB) |
| 0268 | run_hot: frame-level checks, slice-read ICs, string keys wired, concat arms; why edits move the loop | 4bc50cb6 (agent pcall; D3390-D3394; tight -23%/-5%, arrays -14%/-14%, prop1 -19%/-12%, strbuild -15%; net -289 B gz) |
| 0274 | pi cached start | 82edffa9 (agent pstart; D3450-D3452; cached start 1,089K -> 800K instr (-26.5%); pi.bench.ts pool fix) |
| 0272 | Callback array builtins per element | 162c24bd (agent pscan; D3430, D3431; forEach/map/filter/reduce/some 0.77-0.93x quickjs-wasi; heavy -2.3%; in-loop return measured, dropped: V8 register allocation) |
| 0267 | Regexp literal runs as one node (JSON escape variants measured, dropped) | 3431a787 (agent pscan; D3380; regexp compile -10%, 1.85x->1.67x QuickJS; +275 B gz) |
| 0265 | Placement, first instances, compile zone, GC tables behind the arena, floor 87 KiB, compile peaks | c3b74656 (agent pstart; D3360-D3369; idle 448->384 KiB, every row -64 KiB, text 896 KiB; codemode-memory gate leg; compile -2..-5%) |
| 0266 | new Error, new Promise (items 1-3 were done by 0232b) | 07c56383 (agent pidle; D3370; new Error 28.0k->15.4k instr (QuickJS 24.2k); fanout -4%; +161 B gz) |
| 0258 | GC: prefix latch and skip, growth past the target, knee at 1 MiB | c1dd82cb (agent pgc; D3290-D3294; heavy 4736->3904 KiB, strbuild 24.2->11.9 MiB, json-objects -18%; retune, survivor discount, nursery w/o barrier measured, not built) |
| 0264 | Cold Unicode tables out of linear memory | eed09e26 (agent pscan; D3350, ABI 7; data 92->41 KB, 2 initial pages; -64 KiB/row waits for dlmalloc need <= 88 KB) |
| 0259 | Known builtins skip the lookup | 6dcf06cb (agent pcall; D3300, D3301; Math.floor/isInteger/max/isArray -20..-25% instr; +648 B gz; FastCall and int cases measured, dropped) |
| 0262 | Object and collection ops | 2ea5091f (agent pidle; D3330-D3332; spread 0.32x QJS, fromEntries 1.02x, padEnd 1.09x, comparator sort 2.56->1.55x, Map/Set ~1.4x; +803 B gz) |
| 0263 | Compile speed; intrinsic names out of the shipped module | 45bb0280 (agent pstart; D3340-D3343; compile -5..-8%, small runs -2..-3%, -4,078 B gz; compile zone dropped: memory) |
| 0260 | Byte kernels: JSON scans, escapes, find tails, regexp first bytes | 43679e13 (agent pscan; D3310-D3313; media -17%, fanout -12%, heavy -8%, text -4%; +628 B gz net; simd128 flag alone -764 B gz, owner) |
| 0261 | Instantiation and sandbox setup costs | 29a129a5 (agent pstart; D3320-D3322; one export, ABI 6; new sandbox -13.7%, sequential -6.9%, -314 B gz; cold tables designed, not built) |
| 0257 | Idle memory: elastic shadow stack, seeded dlmalloc segment | 6f25c16e (agent pidle; D3280-D3283; idle 576->448 KiB, every workload -128 KiB but heavy; +624 B gz net) |
| 0256 | Per-VM and per-byte costs: base injection, hash keys, zeroing | 2e547378 (agent pstart; D3270-D3273; new sandbox -28%, small bodies -7..9%; zeroing dropped) |
| 0249 | djs-embed: report and shrink an instance's heap after reset | d0957337 (coordinator; D3247; djs-embed 0.1.1, CHANGES.md) |
| 0240 | djs-embed: the native embedding crate (E1–E7) | e847b7fa (agent embed; D3180-D3184) |
| 0245 | djs-libm: libm's functions as a djs crate | 4771aa63 (agent libm; D3215; no third-party runtime crate in djs-core) |
| 0246 | djs-embed for Gondolin's targets: cross-builds, image portability | 439f6b7a (agent libm; D3220; scripts/cross-check.sh, 4 targets identical) |
| 0247 | The hook benchmark on djs-embed | 017ae943 (agent embed; D3225, D3226; examples/hooks-bench) |
| 0241 | ES modules: module goal, loader, linking and evaluation (M1–M3, M6, M7) | dbb7ee0e (agent modules; D3190-D3194; folded into `embed`, D3175) |
| 0244 | TextEncoder and TextDecoder (UTF-8) (B1) | 67425ca2 (agent encoding; D3210, D3211; embed-only) |
| 0243 | Synthetic modules, import() through the loader, modules in djs-embed (M4, M5) | 32d07ff7 (agent embed; D3235, D3236) |
| 0242 | test262's module tests | 2a6d1fb2 (agent t262; D3230, D3231) |
| 0248 | Top-level await, JSON modules, module positions (M8) | f5b973ef (agent modules, finished by the coordinator; D3245, D3246) |
| 0001 | Workspace skeleton and process | initial commit |
| 0003 | Lexer | e4a42c3 (agent lexer; parser follow-ups listed in the issue) |
| 0005 | Values, arena heap, strings, atoms, objects | dc751e2 (agent heap; follow-ups in the issue) |
| 0023 | djs-wasm + JS host package | d4fb4a4 (agent num; djs runs in node; vm_new 11 us; 132 KB gz at opt s) |
| 0028 | P1-2 runtime | 468f874 (agent heap; prelude at Vm::new: 92 us native / 146 us wasm; Error stack) |
| 0029 | P1-5 Loops and iteration (compiler + iter builtins) | 8cc5aa2 (agent lexer; +1,774 test262) |
| 0030 | P1-5 runtime + 0028 leftovers + GC audit | 9f35b6f (agent heap; 4 parts) |
| 0041 | Async/await, generators (compiler) | f93fa30 (agent lexer; codemode body is a real async function) |
| 0043 | wasm size audit (pass 1) | a35c5e8 (agent heap; stripped 1,200 -> 948 KB; base 502 -> 288 KB; second code pass deferred until wasm-opt numbers) |
| 0042 | Async generator runtime, function kinds, host rejections | 6e3c965 (agent heap) |
| 0037 | P2 Promises, jobs, async host calls, suspendable frames | bd6f974 (agent heap; 3 parts) |
| 0036 | P1-6 Destructuring + tagged templates | 234fd3c (agent lexer; +~1,940 test262) |
| 0052 | Bloat investigation | 4fe04f1 (agent bloat; report + 5 analysis scripts) |
| 0057 | Size quick wins Q1-Q6 | f26f265 (agent bloat; code -18%; main now 1,241 KB, 428 KB gz) |
| 0048 | P3 TypeScript | c3261f9 (agent lexer; strip-types 4,053/4,053 byte-identical vs ts-blank-space) |
| 0050 | RegExp completion | e214e54 (agent num; \p{} on by default +27 KB gz; RegExp promoted; pi image regex fixed) |
| 0046 | BigInt | 63d8468 (agent heap; BigInt 1135/1142; active 98.8%) |
| 0033 | JSON + RegExp builtins, regex literals | 8b5ccfb (agent num; active 32,303 / 32,718) |
| 0040 | P1-7 Classes | 2d08a6c (agent lexer; test262 active 97.1%) |
| 0096 | Compiler structural speedups | 5547d5ec (agent lexer, archived; compiles -8..-10% more; typescript.js now fewer instr than quickjs-wasi) |
| 0092 | Compiler size + compile speed | 79a2faa8 (agent lexer; typescript.js compile -37% wasm instr; compiler -7% size) |
| 0086 | Bytecode quality | 8fbd04f (agent lexer; tight -38%, prop1 -33%, call1 -22% wasm instr; renumbering measured slower, not merged) |
| 0084 | Long tail part 2 | a7a38ed (agent lexer; test262 failures 56 -> 43, all by design or routed) |
| 0082 | The long tail | 5a4ba6a (agent lexer; test262 failures 203 -> 56; Known differences in TESTING.md) |
| 0065 | Decorators (TC39 + accessor + TS legacy) | f4894f5 (agent lexer; strip-types 4,316/4,802, 0 differ) |
| 0058 | Compiler: using, completion values + Goal::Eval, import() | 8bc39dd (agent lexer; strip-types 4,085/4,802, 0 differ) |
| 0075 | Build identity + Float32 NaN | df34400 (agent num; D1750; libm pinned =0.2.16) |
| 0076 | Unicode normalization | 9825c90 (agent num; +20.5 KB gz, feature on by default D1760; 400,680/400,680 conformance) |
| 0061 | String append + JSON source text | dbd2e8d (agent num; 10M appends 574 -> 150 MB RSS; JSON 142/142) |
| 0059 | Indirect eval, Function ctors, queueMicrotask | 4435b3b (agent infra; active 37,464 / 37,722 = 99.3%; pi 215/226) |
| 0064 | djs repl | 31797b6 (agent repl, archived; docs/cli.md; follow-ups: tab completion, interactive .step) |
| 0077 | deser deps investigation | report (agent deps, archived): no new deps; quick wins -> 0078 |
| 0089 | pi snapshot collect fix | 68343b1 (agent snapshot, archived; snapshots 936 -> 498 KB; DETERMINISTIC_VERSION 2) |
| 0088 | Snapshot design research | 6c0e381 (agent snapshot; recommends A now, B long-term, defer C; owner decision pending) |
| 0110 | pi-like library hot spots | 51a775b8 (agent perf; pi-like -14.3% wasm instr; D2090) |
| 0107 | Direct native-to-closure calls | 86e9ef07 (agent perf; higher-order -13%, forEach -12.8% wasm; D2060) |
| 0100 | Native codegen: typed locals in Rust | 740803ce (agent perf; forEach -34%/elem wasm, higher-order -10%) |
| 0093 | run_hot: tier-0 loop + compact calls | 22495ce3 (agent perf; plain bytecode 0.44-0.63x quickjs-wasi; calls ~1x) |
| 0085 | @fast leaf entries (57) | 0dd2c96 (agent perf; pi-like 3.6x -> 1.8x quickjs-wasi in wasm instructions) |
| 0081 | Perf anatomy | report (agent perf): plain bytecode at par in wasm; gap is builtins/iteration; P1-P10 |
| 0072 | Determinism checks in the gate (both parts) | 38f0c91 (agent determinism, archived; D1720, D1725) |
| 0104 | wasm size pass 2 | c154d535 (agent num, archived; -29.4 KB raw, -4.9 KB gz; follow-ups in owned areas) |
| 0099 | Cold-start memory + verify bitmap | 27314d59 (agent num; cold return-1 3.81 -> 2.81 MiB; tool-heavy cold 4.00) |
| 0094 | Baseline wasm memory | ade72f0f (agent num; pi warm start 3.50 -> 2.13 MiB; stack 1 MiB -> 256 KiB) |
| 0087 | Allocation churn + wasm memory | 2d24853f (agent num; strbuild 57.8 -> 35.5 MiB, json 21 -> 14; to-space reuse measured worse, dropped) |
| 0078 | Leaf quick wins | 73836fe (agent num; wasm ASCII 4x, non-ASCII wire decode -35..40%) + test262 property-escape speedup 1cbfc29 (D1783-D1785; gate test262 187 -> 133 CPU-s) |
| 0071 | GC points + raw images slice-independent | f14da99 (agent num; D1710, D1711) |
| 0074 | Fuel overshoot carried across runs | 793e29d (agent determinism; D1740) |
| 0073 | Replay journal + canonical hash | 37e6172 (agent determinism; D1730) |
| 0068 | Deterministic mode for VM and Sandbox | 971036e (agent determinism; D1680) |
| 0067 | Host inbox (async host results as macrotasks) | 7988b76 (agent determinism; D1670) |
| 0066 | pi adapter determinism fixes | 6c523da (agent determinism; equal polls cold/warm; pi suite 221/226) |
| 0055 | Determinism investigation | b30f154 (agent determinism; native/wasm images already identical; issues 0066-0075) |
| 0079 | Integration efficiency | 6ec6e37 (agent devflow, archived; lock 89% -> 47%; merge-stats.sh; slow-test report) |
| 0053 | Dev-flow test fixes | e1f4d63 (agent devflow) |
| 0190-0196 | SM migration: slot names (D2730), named slots (D2731), construct temporaries + iter_next_loc (D2732), finally completions (D2733), roles deleted (D2734), one compile per load (D2735) | 9cc8741b (agent sm) |
| 0198 | Dump performance: corpus dump p50 1.42 -> 0.43 ms wasm, totals 3,243 -> 610 ms; data cases 2-6x (D2800-D2802) | 429184db (agent dumpperf) |
| - | base_equals_a_compiled_realm test fixed (8f0fdd72); gate recovers from incremental corruption (D2896, b55180dd); CLI/REPL call states (D2894) | agent pjh |
| 0220 | Guide rewrite: Using djs / How it works / Reference, JS API, dumps, CLI, pi page; live Run/Continue with debugger pauses at exact positions (D3050-D3054) | 13002add (agent guide) |
| 0238 | Benchmark charts (chart.rs, 9 SVGs) + host-bridge benchmark: djs ~2x faster in, 7-10x out than best QuickJS (D3165, D3166) | 005cd667 (agent bridge) |
| 0229 | Benchmarks page (docs/guide/benchmarks.md): 7 wasm engines incl. monty, 9 codemode workloads, ops table; djs fastest geomean (QuickJS 1.17x) (D3110-D3114) | dc92bc22 (agent benchpage) |
| 0236 | Construct path: new C() parity, Map/Set/Array/Date new entries faster than QuickJS (D3160-D3164; shipped 426.8 KB, ~3.2 KB left) | c441a76f (agent pnew) |
| 0232b | Promise closures, then/resolve fast paths, async state at first await, allSettled/any in Rust (D3155-D3159) | add476fa (agent pasync) |
| 0237 | Fuzz seed 689441: harness false alarm (node's invalid-date message), mapped in plain-node.mjs (D3152) | 2e658c5b (agent pjr) |
| 0235 | Plain-dump fuzz findings 342347/344676/208872: block code vs late bindings list-scheduled (D3150), free subclass reading base's factory-local name (D3151) | 0bbb724d (agent pjr) |
| 0231 | Arrays/strings/collections perf: sort cmp 1.62x, default sort 0.74x, Map/Set 1.3-1.7x, a+b 1.33x, push 1.18x, Array.from 1.25x; gate self-test leg (D3125-D3129) | 0133eb35 (agent parr) |
| 0232 | Async perf: await 0.16x, async call 0.12x, Promise.all ~1.2x of QuickJS (D3130-D3133) | f037273d (agent pasync) |
| 0230b | @fast entries: substring/at/repeat/pad/String()/isInteger/toFixed now 1.1-1.5x QuickJS (D3124) | 2648d784 (agent mathfast) |
| 0233 | Regexp perf: exec 0.78x, test 0.58x, replace 1.14x of QuickJS; compile cache (D3135-D3139) | 51d4a5fe (agent pre) |
| 0230 | Builtin calls: pure leaves in the hot loop, bgen helper inlining, Math.max/min @fast (D3120-D3123) | b1419ffb (agent mathfast) |
| 0234 | Memory footprint: arena growth 1/8, exact reserve, staging buffer, GC leaf discount (D3140-D3144): idle 640->576 KiB, fanout 2496->1792, json 1856->1472, heavy 4864->4480 | 373e9422 (agent pmem) |
| 0228 | npm package @earendil-works/djs 0.1.0 ready (dry run): dist JS + d.ts, three wasm entry points, publish workflow, gate leg (D3105-D3109) | fe7f7083 (agent npm) |
| 0226 | Shipped/slim wasm with unchecked heap (D3100): -8.1/-8.4 KB gz, every workload 4.5-30% faster; hot.rs slot access through access.rs | 5df8c9bc (agent heapx) |
| 0224 | Perf regressions fixed: regexp compile, stringify (arena tail, key cache), gc (slot plans, fused pass), prelude compile; guards (D3080-D3084) | c380a34d (agent perfreg) |
| 0227 | REPL .dump without an argument prints to stdout; clear messages without --frozen | 130fbfc3 (agent repld) |
| 0225 | Binary bloat: shipped 442.6 -> 422.3 KB gz (1.473x, under budget), slim 357 KB (D3090-D3095) | d11133eb (agent bytes) |
| 0223 | Measurements refreshed; inline generated numbers in prose (D3070); status.py measures pi/startup/dumps/bounds/heap/bench | a8b704d8 (agent meas) |
| 0222 | sleep-dump example instant (release dump module, compile cache), output before sleeps, 1 s; --restart fixed | fde5b7f4 (agent sleepy) |
| 0221 | `debugger;` pauses in the CLI: REPL .c/.abort, run/resume --debugger (D3060) | 00cd7d63 (agent dbg) |
| 0219 | Compile cache across VMs + suspension maps carried between dumps (D3040, D3041; dump module only) | d92b15f4 (agent lazy; pi -6% instructions per session) |
| 0218 | Lazy function compilation (D2990-D2995; native + dump module) | 2a4b23a8 (agent lazy; big scripts ~2x faster compile, pi dumps -3..5%) |
| 0217 | Lookahead scanner: regex after a block statement (try/finally lookahead) | fc9b1171 (agent pjp) |
| 0216 | Dump fluff audit: byte-minimal dumps (sleep 716 B, pi ~-48% raw), ranked queue for 0207 | c7031439 (agent fluff) |
| 0213 | Generic host bindings: $djs.host(name), host identities, Sandbox globals/bindings, CLI --bind (D2970-D2973) | a5695fbd (agent hb; ABI 5; per-run bindings left out) |
| 0214 | Conflict-free derived files: smap summary regenerated, dump-size merge driver by case | ba956eb9 (agent pjd) |
| 0212 | Exporter cleanup after format 2; docs site copies js/src .js files | cbe1109e, 4a67076d (agent pjd) |
| 0209 | Plain dump data bugs: deferred references, static code blanked (D2950), runtime-made objects as helper calls (D2951), TS parameter properties | 7e5855cc (agent pjd) |
| 0205 | Retire format 2: plain dumps are the only format (D2920, D2921) | ee23d3c6 (agent pjf; loader/resume/prims/jump_if_loading deleted, ABI 4, 131 plain goldens; dump module -19.6 KB gz) |
| 0208 | Fuzz plain dumps (D2940, D2941) | 9faa2640 (agent pjz; ~1,100 programs, ~25 signatures, all fixed but 2 deliberate refusals; 26 corpus cases) |
| 0210 | Compiler: handlers of patterns/yield* in dead code (D2960) | 9c8fcbb7 (agent pjk) |
| 0203 | Plain encodings for remaining refusals (D2871-D2881) | 6cc75827 (agents pjx, pjr; corpus 0 refusals, v2 192/193, private-field instances refused by design D2878) |
| 0204 | Host hooks for plain dumps: $djs.seed/resume, Sandbox/pi/CLI/REPL load and write plain dumps, plain is the Sandbox default, sleep-dump on plain (D2890-D2898) | 153e642b (agents pjh, pjm; CLI/pi write format 2 unless asked until 0205) |
| 0202 | Origin tracking (D2870): continuations dumped as activations of their origin | 2cca1e52 (agent pjx; chain links within 512 B of an uninterrupted dump; corpus plain text 36.0 to 24.5 MB) |
| 0201 | Plain-JS exporter (format 3, DumpOptions::plain; D2860, D2861) | e0057402 (agent pjx; 1,197/1,197 idle points continue in djs, 1,187 links in node; 1 refusal ratcheted in tests/plain-refusals.txt) |
| 0206 | Site records: pattern nodes (D2852), transparent TS (D2853), Decl.at, ctor params | 10eac128 (agent pjc; 1,063/1,063 complete paths) |
| 0200 | Compiler site-structure records for plain dumps (D2850, D2851) | 0cd63ec1 (agent pjc; 1,062/1,063 sites with complete paths) |
| 0199 | Plain-JS dumps prototype: continuations with origin tracking; 1,161/1,161 harvested identical in djs and node; bounded re-dumps; recommends switching (D2830-D2833 proposed) | cdd46c56 (agent plainjs) |
| 0197 | Gate waits: bgen and doctests legs dropped, one test binary per package, targets guard (D2790-D2792) | 823103e5 (agent gate-speed; core change gate ~65-89 s) |
| 0189 | Host calls as data: per-call state, {call, save, resume}, tasks; sleep example 77 lines (D2770, D2771) | 891fc12c (agent hostcalls) |
| 0195 | pi adapter next mode: call ids as call states (D2772) | 6a8759bd (agent hostcalls) |
| 0188 | Suspension design review: switch to SM (state machines in the compiler); residualizer prototype | d7b62185 (agent critic) |
| 0183 | Gate in seconds: gate.py legs + input-hash cache, merge lock only for ff, clippy combos, --full worktree (D2660-D2669) | 1638b342 (agent gate-speed; docs 249->8 s, js 252->12 s, core 407->127 s) |
| 0187 | Removed djs heap and .image; .heap kept (D2269) | 6d857a55 (agent snapshot) |
| 0184 | Dump refusals closed (finally/switch D2627; using/destructuring/for-in/matchAll/helpers D2628); cached name table D2626; dump costs measured | fbb35ee1 (agent portable; 0 refusals at 1,063 idle points) |
| 0186 | ARCH/TESTING: dumps persist, images in-process, packaging B | e6705afe (agent example) |
| 0185 | Guide on Elanor d3184572: smaller type scale, inline code scale, tokens license (D2201) | e18ca671 (agent design) |
| 0177 | Images in-process only; packaging B; dumps stored zstd; maxFuel fix (D2700-D2704) | 62413af5 (agent example; shipped 440.5 KB gz) |
| 0176 | pi's future shape: prelude-next, adapter next mode, dumpSession/resumeFromDump, fuel across sync calls (D2650-D2653) | 380df83a (agent example) |
| 0182 | No helper code in dumps (D2622), computed class keys refused (D2623), Math.random in dumps (D2624), goldens D2625 | 8a9a7e70 (agent portable; sleep dump 3,159 -> 1,308 B) |
| 0178 | Dumps across builds: golden fixtures, two-commit check (D2619); exporter fixes D2617-D2621 | 4ee8c2c2 (agent portable) |
| 0175 | Sandbox run API on host-driven runs (D2633-D2635); packaging B (dump module) | 7f380233 (agent example; dumper +96.8 KB gz) |
| 0174 | REPL/CLI: tools, waiting inputs, .dump/.restore/.dump-every, run --dump-after, resume (D2600-D2604) | 242f8294 (agent repl) |
| 0179 | examples/sleep-dump: dump while a host tool sleeps, restart, continue; Sandbox begin/resume (D2630-D2632) | 19fe4b71 (agent example) |
| 0180 | Dumps without comments: "djs-dump 2"; directive (D2640), djs resume --explain (D2641) | dd98ec06 (agent nocomment) |
| 0181 | atob/btoa/performance.now: already provided (engine + pi adapter); docs/web-globals.md | b73b16c0 (agent globals) |
| 0172 | Exporter: continuations, re-enactment, dump_report; --dump-every-idle in the gate (D2610-D2616) | 23835fa9 (agent portable; 1,197 idle points identical) |
| 0171 | Loader: $dump.resume, cells, pending calls, handles; v2 fixtures (D2583-D2585) | 38a37048 (agent portable) |
| 0170 | Classes and private fields in dumps; Vm::load_dump with $dump; jump_if_loading (D2580-D2582) | 8b78bca5 (agent portable) |
| 0169 | Suspension maps in the compiler, pinned (D2570) | e43e7e20 (agent bloat; 1,063 sites in 315 cases, 53 unsupported) |
| 0173 | Corpus idle points via host.later (D2590) | 90aa5acf (agent infra; 1,194 idle points in 294 cases) |
| 0168 | Dump bug: closures held directly in bindings skipped the factory; compile-based checker (D2355) | 494dbd00 (agent portable) |
| 0167 | Semantic dumps: Vm::dump, .dump/.restore, Sandbox.dump/load, TS dumper prototype (D2352-D2354) | 6be9cd54 (agent portable; off in djs-wasm: +32 KB gz) |
| 0151 | Base heap 325 -> 186 KB, every builtin kept (D2440-D2450) | 88356782 (agent bloat; -42.7%, 3,100 cells) |
| 0162 | pico speed findings: host strings in place (D2551), reduce one frame (D2552), species/ArrayCreate (D2554), stringify into heap (D2553); fuel rule not adopted (D2550) | 0c31e693 (agents speed, speed2) |
| 0166 | Parser depth kept 550, regexp 212 (D2545); GC thresholds from BASE_END (D2544); stack overflow reported (D2543) | 866e73fd (agent heap) |
| 0165 | Sliced strings (D2542); steps 2-3 deferred | 01817649 (agent heap; log-5mb arena 12.0 -> 7.2 MiB, snapshot 1.75 -> 0.98 MiB zstd) |
| 0163 | Seeded hashing: SipHash-1-3, per-VM key (D2433) | 4b3bff97 (agent strings; COMPAT_VERSION 2) |
| 0161 | Safe heap access (D2520), unsafe-heap feature, Vec hygiene (D2521, D2522) | c169e192 (agent audit; -9.7 KB gz; module 441.8 KB) |
| 0158 | Instance memory: fresh Sandbox 18 -> 11 pages (D2540, D2541) | 47d32099 (agent heap; 128 KiB stack, MAX_DEPTH 550, coded base outside memory, ABI 2) |
| 0164 | Image compatibility by dependency descriptor (D2265-D2268) | cb43e070 (agent snapshot; container format 3) |
| 0159 | Twin re-benchmark: 54 @fast + 2 @native dropped (D2310); wmeasure fails loudly | ec8042f5 (agent perf; full 445.1 KB, slim 379.3 KB) |
| 0160 | Slim build: full + unicode features (D2411-D2413, D025) | 7074117e (agent slim; full 450.4 KB 1.57x, slim 385.8 KB 1.35x; gate legs) |
| 0155 | instr.py fixed + user/builtin split (D2309); no stale stack slots in images (D2308) | f1095c99 (agent perf; pi-like: 47% user bytecode, 39% builtins, 12% GC) |
| 0156 | Architecture bloat audit (research) | 4f53e325 (agent audit; docs/architecture-bloat-audit.md: no big misstep; floor ~0.75-0.8x; memory on par with qjs) |
| 0157 | Pages deploy retry | b7233a0f (agent pages) |
| 0153 | Wasm JIT study (D2510: not now) | b6fd22ff (agent jit; docs/wasm-jit.md; prototype 3-8x after TurboFan, but scripts too short) |
| 0154 | Slow spots from pico benchmarks (D2305-D2307) | 0917b848 (agent perf; keys spread 593 -> 44 ms; Array.from length 168 -> 101 ms; tiny callbacks -10..-40%) |
| 0152 | Lessons from pico (research) | 60fafe0a (agent pico; docs/lessons-from-pico.md) |
| 0150 | Base string dedup, two-level atom table, analyzer session view (D2430-D2432) | eb57178a (agent strings; fresh REPL session image 34.6 -> 11.5 KB raw) |
| 0149 | Slim codemode build (research) | 9d3a9c8c (agent slim; docs/slim-codemode.md: slim cargo feature + second module, 399.6 KB gz prototype, 1.39x) |
| 0148 | Single snapshot format (D2400); builtin-created shapes pre-created (D2067) | de5efbcf (agent heap; builtins add nothing to the session region in any order; +648 B, props +1.4%) |
| 0147 | Immutable builtin prefix, session images (D2062-D2066) | ae8771c7 (agent heap; prefix write barrier; DJSN format 2; empty Sandbox 1 KB; builtin-created shapes still order-dependent -> 0148) |
| 0146 | Frozen-builtins VM option (D2304) | af8497bb (agent perf; flag on <=0.8%; pi start w/o lockdown 3 ms -> 0.40 ms, 480 -> 376 KB) |
| 0145 | Stable append-only builtin registry (D2371) | 09dfb743 (agent bloat; 1,409 entries; gate check; module size unchanged) |
| 0144 | Frozen builtins: design + prototype (research) | e919a0a1 (agent heap; docs/frozen-builtins.md: immutable frozen prefix, no laziness; separate space +3-6%) |
| 0142 | Goldilocks snapshots (research) | e979b0ee (agent portable; docs/goldilocks-snapshots.md: layered reference + two tiers) |
| 0143 | Why a fresh heap is 300 KB (research) | 89a615a3 (agent bloat; docs/empty-heap.md: lazy builtins -> ~10 KB fresh VM, 8-11 weeks) |
| 0141 | Portable snapshots: design + cross-build prototype (D2350) | ff288fa1 (agent portable; docs/portable-snapshots.md; 1,057/1,057 corpus idle points transfer across 406 commits) |
| 0140 | Snapshots across djs versions (research) | 8b50738b (agent snapshot; docs/snapshot-versioning.md: journal as durable record, snapshot as same-build fast path) |
| 0137 | Callback loops via %EachDense (D2303) | 9dddc84c (agent perf; pi-like -7.7% -> 0.87x quickjs-wasi, higher-order -31%, -196 B) |
| 0139 | Base image becomes the first VM's arena (D2060) | 91a406d0 (agent heap; -0.31 MiB per Sandbox/pi instance) |
| 0138 | Shared read-only builtin segment: design study (not built) | 5d66ef74 (agent heap; docs/shared-segment.md: don't build now; lazy variant 6-7 weeks) |
| 0136 | Base layout stability: growable cells last, atom growth 1.25x (D2057, D2058) | c4993afa (agent heap; empty Sandbox snapshot 15.7 -> 0.8 KB, REPL dump 16 -> 0.8 KB) |
| 0129 | pi-like hot spots: JSON word scans, slice/join, CreateDataProperty (D2300-D2302) | 7c631680 (agent perf; pi-like -12.7%, 0.94x quickjs-wasi) |
| 0133 | Heap dump analyzer, Rust container (D2264) | 104f8a1e (agent snapshot; djs heap; snapshot sizes re-measured) |
| 0135 | Why heap dumps are big: REPL containers, Heap tab own-vs-base (D2340) | aee70c1b (agent bloat; REPL dump 341 -> 16.4 KB; 3,723 of 5,768 base cells are builtin functions) |
| 0134 | Faster old-region walk (D2055); young-sized threshold rejected (D2056) | e4257900 (agent heap; pi-like -3.3%, props -3.3%) |
| 0132 | json peak regression analysed, accepted (D2054) | 0616aeab (agent heap; + pi-like GC profile: 9.1% of instructions) |
| 0131 | Size: decomposition stream, derived compositions, message builder (D2337-D2339) | ef739b01 (agent bloat; -6.3 KB, 454.6 KB, 1.586x) |
| 0130 | Codemode feature usage (research) | b0d92946 (agent infra; docs/codemode-feature-usage.md; no Unicode props/normalization -> 420 KB, 1.47x) |
| 0128 | Page allocator in djs-wasm (D2053) | 0163f92b (agent heap; peak memory halved on big heaps: strbuild 38.6 -> 19.5 MiB) |
| 0126 | Size: paths, no_std panic handler, location-detail, Unicode recoding (D2331-D2336) | acf388af (agent bloat; ~-20 KB gzip; main 460.9 KB, 1.608x) |
| 0127 | Size: internal names out of image, natives pruned, inline threshold (D2253-D2256) | f39803d1 (agent perf; 472 -> 462 KB with 0126 Unicode, 1.612x) |
| 0125 | GC: full first collection; aging rejected; perturbation method (D2045-D2048) | c38968ff (agent heap; strbuild peak back to 25.5 MiB) |
| 0122 | wasm size: image ordering + codec, size gate (D2251, D2252) | 560008b9 (agent perf; 529.9 -> 509.5 KB gzip, 1.78x) |
| 0123 | Why djs is bigger than QuickJS (research) | 36fe5b14 (agent bloat; docs/size-vs-quickjs.md: ~half Rust density, ~half the bytecode image) |
| 0120 | Old generation phase 1 (D2041-D2044) | 4f407762 (agent heap; GC time -8..-51%, pi-like -5.7% instr, pi cold peak 3.00 -> 2.25 MiB; phase 2 not built) |
| 0124 | Every file reference in the guide links to GitHub (D2104) | c432fcbf (agent docs; 117/117 guide path mentions linked; check enforces) |
| 0121 | Corpus expansion to 300 cases; short ratchet reasons (D2282-D2284) | e06e0d20 (agent infra; 295/300 vs qjs; follow-ups: fake tool discovery +404 runs, generic results +429) |
| 0117 | Compact snapshot images (D019, D2260-D2263) | ff1048b1 (agent snapshot; waiting pi session 546 KB -> 2-9 KB) |
| 0119 | Live editor for guide examples (D2103) | 541b30cb (agent docs; textarea overlay + JS port of highlight.rs, tested for parity) |
| 0116 | JSON in place, flat_fast, search (D2250) | 5c73183d (agent perf; pi-like -4.3%, json-indent -13%) |
| 0118 | Redacted codemode corpus (150 cases) | e08736a7 (agent infra; djs matches qjs 145/150, 5 = qjs bug) |
| 0115 | Guide self-contained (owner rule) | f829f68d (agent docs; D2102; goals.md; enforced by check) |
| 0114 | Guide design: Elanor | f93c1058 (agent design, archived; vendored published packages, D2200) |
| 0113 | Docs follow-ups | 6f687be1 (agent docs; generated status D2101, search, live disasm) |
| 0103 | Human-facing guide (djs-docs + 10 chapters) | 46667f42 (agent docs; Pages workflow) |
| 0112 | Guide chapter: determinism | d8282419 (agent infra, archived; guide complete) |
| 0111 | Prototype property order | d5e74b9a (agent infra; D2150) |
| 0109 | Guide chapters: builtins, host, testing | 667f8efa (agent infra; reviewed by docs) |
| 0108 | Name inference, syntax messages, statics order | 392ec528 (agent infra; D2070-D2072) |
| 0106 | Stack follow-ups | e9887a60 (agent infra; prepareStackTrace D2050; <input> frames D2051; prototype-last order D2052) |
| 0105 | Stack trace details | 5c512a7d (agent infra; stackTraceLimit; qjs call positions; difftest stacks directive) |
| 0102 | pi polish | 1d5336a7 (agent infra; pi suite 221/226 unchanged; captureStackTrace; REPL completion and .step) |
| 0097 | Finish the later group | 443e5933 (agent infra; later group empty; active 38,069 / 38,109 = 99.9%) |
| 0095 | Docs coherence + README | 7a4780bb (agent infra; README, ARCH reviewed, decisions-index) |
| 0091 | dense leaves -> @fast, fromCharCode/URI | c62bcc01 (agent infra; arrays/strings now ahead of quickjs-wasi in wasm instr; D1910) |
| 0090 | Natives retry, resizable TA, JSON slow path | dee4dc9b (agent infra; JSON with a Date 18.1G -> 1.2G wasm instr) |
| 0080 | for-of/iteration fast paths + natives wave 2 | fd5a6d1 (agent infra; for-of 5,433 -> 738 instr/elem) |
| 0063 | D015 + bgen Rust backend v1 (35 natives) | 9f662b7 (agent infra; higher-order 6.8x -> 2.3x qjs; +80 KB code) |
| 0101 | Mark-compact collector (D018, D2040) | 1a41ac7b (agent heap; peak memory -3..-52%; Cheney kept for canonical_hash) |
| 0098 | Base image + shapes code size | 87c5e0ce (agent heap; base.img -21.5 KB; module -25.6 KB; atom 3/4 load rejected) |
| 0083 | Shapes (parts 1-3) | 9e7bcfd5 (agent heap; D1831-D1832; objects -27..-33% bytes; literals/ctors ~3x faster) |
| 0069 | Host OOM status | 893495f (agent heap; D1690) |
| 0070 | Collect-and-retry at a failing allocation | 42b7fc5 (agent heap; D1700; natives not yet) |
| 0062 | Property access ICs (part 1) | 5671e8c (agent heap; global read 10.4 -> 1.3 ns; props -14..-18%) |
| 0060 | Out-of-memory recovery | b7c83a8 (agent heap; D1600 reserve, D1601 GC threshold in image) |
| 0056 | String/regex hot paths | 6d24f26 (agent num; test262 active run 250 -> 90 CPU-s, 61 -> 17 s wall) |
| 0051 | Remaining builtins | df48233 (agent heap; all promoted features 100%) |
| 0054 | pi follow-ups | 69ee33c (agent infra; pi suite 213/226; OOM recovery bug -> heap) |
| 0049 | pi codemode adapter | e39a47e (agent infra; pi's suite 204/226 on djs; start 0.49 ms vs 3.2 ms) |
| 0047 | Dev-flow investigation | report in issue file (D012 adopted) |
| 0044 | djs runs the shared difftest prelude | a214890 (agent infra; difftest ratchet 52 -> 38) |
| 0045 | Proxy | 7427f4f (agent infra; Proxy 352/375; ~5,000 behavior cases vs qjs) |
| 0039 | Binary data | c8aefb6 (agent infra; DataView 445/449, TypedArray 841/849) |
| 0038 | Builtins wave 3 | e43d075 (agent infra; Map/Set/Weak*/Reflect/Date; test262 active 64.8%) |
| 0034 | Core builtins wave 2 | a05575b (agent infra; Array 2,461/2,680, String 688/1,040; gate back to 60 s) |
| 0035 | Interpreter call-path performance | 2779e53 (agent heap; calls 7.5x -> 3.35x qjs, loop 9.6x -> 3.8x) |
| 0031 | Core builtins wave 1 | 25fdfa7 (agent infra; test262 active 2,961 -> 7,687; leftovers to 0034) |
| 0032 | Base snapshot | 60a816e (agent num; vm_new 144 us -> 0.4 us in wasm) |
| 0026 | Leaf performance sweep | 04fc8fa (agent num; stringify -24..-54%, GC -11..-19%; opt-level stays s) |
| 0007 | test262 on djs + ratchet in gate | 2312924 (agent infra; 2,961/20,124 active; gate runs all active in 4.2 s) |
| 0016 | djs in difftest + gate | b01a03a (agent infra; 50/154 pass; djs 4-9x slower than qjs on calls/loops/props) |
| 0027 | P1-2 Objects/privileged mode (compiler) | 2e11de2 (agent lexer; test262 compiling 26.0k) |
| 0022 | E2E wiring | f235cdd (agent heap; djs run works; 29 e2e cases x 3 modes) |
| 0025 | P1-3 Exceptions + P1-4 leftovers | d45e837 (agent lexer; test262 compiling 24.7k) |
| 0024 | P1-1 Functions and closures (compiler) | ad6c70f (agent lexer; test262 compiling 11.4k -> 23.5k) |
| 0014 | P0 compiler | 5c5ce95 (agent lexer; 31 e2e programs match qjs; test262 sweep no panics) |
| 0021 | Outbound direct heap reader | 91b5ae5 (agent num; 1 MiB string at memcpy speed; 1.9-5.9x faster than JSON path) |
| 0015 | P0 interpreter and embedding | 2373382 (agent heap; P0 + most builtin-free P1 ops; e2e left to 0022) |
| 0020 | Flaky difftest timeout | 6818440 (agent infra; D1200 timeout convention) |
| 0018 | Inbound wire format | 95afebe (agent num; beats JSON path on all datasets; node tests in gate) |
| 0019 | Benchmark harness | 0bb9d9b (agent infra; baseline in tests/scores/bench.tsv; wasm 181 KB stripped, 85 KB gz) |
| 0017 | djs-bgen v0 | 8496b74 (agent infra; Rust, no deps; D1170-D1173; --check in gate) |
| 0011 | Regex engine core | d57c4a9 (agent num; 13.6k qjs cases; \p{} deferred, D1112) |
| 0013 | Bytecode table and tools | 96c4a0a (agent lexer; 147 opcodes) |
| 0012 | Native JSON (leaf) | 9f437fa (agent heap; parse ~80% of node, stringify ~50%) |
| 0010 | Differential corpus and difftest runner | c5039b3 (agent infra; 165 cases, all pass on qjs) |
| 0008 | Compiler and bytecode design note | 977acdd (agent lexer; docs/compiler.md; D006 accepts it) |
| 0006 | P0 umbrella | split into 0013-0016 |
| 0009 | Copying GC and handle table | 6030aff (agent heap; ~15 ns/cell; LOS designed, not built) |
| 0004 | Number <-> string conversion | 9b0a654 (agent num; matches qjs on 2.1M cases; D1041 differs on >38-digit inputs) |
| 0002 | test262 infrastructure and oracle baseline | 5087390 (agent infra; qjs: 37,569 tests in ~10s, 4 oracle failures) |

## Backlog (not yet written up)

- P1 (split in docs/compiler.md section 10, P1-1..P1-10): functions + closures + the resolution pass, objects/arrays literals, exceptions,
  let/const/TDZ, template literals, destructuring, spread, arrows, classes. The Cheney GC.
- P2: promises, async/await, job queue, async host calls, djs-bgen (checker + JS emitter),
  builtins in the builtin language, base snapshot, JSON, core builtins, djs-wasm, JS host
  package.
- P3: TypeScript type skipper (+ the `strip-types` oracle vs ts-blank-space), enums,
  namespaces, parameter properties.
- P4: snapshot/restore API, deltas, old generation.
- P5: regex engine, generators, Map/Set/WeakMap, Symbol, iterators, typed arrays, …
- Perf track: (shapes now 0083). 0081 structural proposals: P6+P9 done (0093), P8 in progress (0100), P7 (bounds checks
  per cell) open. A one-codegen-unit LTO
  profile for `bench.sh --record` (D1620: default release layouts vary +-15%).
- Perf track: the bgen Rust backend, benchmarks. **Interpreter call path is ~10x slower
  than qjs** (0034: 3.4M plain JS calls 0.6 s vs 0.06 s; sort with comparator 30x): the
  next perf lever, likely for heap after 0030.

## Scores

| date | difftest (djs) | test262 active |
| --- | --- | --- |
| 2026-11-01 | 50 / 154 (11 skipped) | 2,961 / 20,124 (14.7%) |
| 2026-11-01 (0031 part 1) | 55 / 168 | 5,108 / 20,124 (25.4%) |
| 2026-11-01 (0031 part 2) | 74 / 171 | 7,687 / 20,124 (38.2%) |
| 2026-11-01 (0029 done) | ~95 / 175 | 11,773 / 20,124 (58.5%) |
| 2026-11-01 (0038 p1: promotion to active, +2,018 tests) | | 12,354 / 22,142 (55.8%) |
| 2026-11-01 (0038 p2: Map/Set/Weak*) | | 13,049 / 22,142 (58.9%) |
| 2026-11-01 (0038 done + 0037 p1) | 96 / 182 | 14,367 / 22,142 (64.8%) |
| 2026-11-01 (0039 done; binary data promoted, +1,978 tests) | | 18,484 / 24,120 (76.6%) |
| 2026-11-01 (0041 done) | 62 expected failures | 18,833 / 24,120 (78.1%) |
| 2026-11-01 (D011: generators + async iteration promoted, +8,213 tests) | | 22,605 / 32,333 (69.9%) |
| 2026-11-01 (0040 classes done) | 52 expected failures | 31,791 / 32,718 (97.1%) |
| 2026-11-01 (0044 + 0033 done) | 38 expected failures (before 0033) | 32,303 / 32,718 (98.7%) |
| 2026-11-01 (0046 BigInt done + promoted) | | 33,450 / 33,854 (98.8%) |
| 2026-11-01 (0051 p1: iterator helpers promoted) | | 33,879 / 34,283 (98.8%) |
| 2026-11-01 (0050: RegExp promoted, +2,186 tests) | | 36,285 / 36,689 (98.9%) |
| 2026-11-01 (0051 done) | | 36,778 / 37,182 (98.9%) |
| 2026-11-01 (0059: indirect eval + Function, +540 tests) | | 37,464 / 37,722 (99.3%) |
| 2026-11-01 (0082 long tail) | 4 expected failures | 56 expected failures in active (~99.85%) |
| 2026-11-01 (0097: later group empty) | 224 / 230 | 38,069 / 38,109 (99.9%) |

## Id reservations (in flight; check main for the authoritative list)

| what | id | owner / issue |
| --- | --- | --- |
| ObjectClass RegExp, RegExpStringIterator | 25, 26 | num / 0033 |
| ObjectClass Proxy | 27 | infra / 0045 (merged) |
| ObjectClass BigInt wrapper | 30 | heap / 0046 (merged) |
| CellKind BigInt | 24 | heap / 0046 (merged) |
| ObjectClass IteratorHelper, WeakRef, FinalizationRegistry, DisposableStack | 28, 31, 32, 33 | heap / 0051 (merged) |
| ObjectClass RawJSON | 29 | num / 0061 (merged) |
| CellKind AccessorPair, Shape, PropValues | 25, 26, 27 | heap / 0083 |
| object header flag OBJ_DICTIONARY | 128 | heap / 0083 |
| ObjectClass CallSite | 34 | infra / 0106 |
| next free ObjectClass | 35 | |
| func_flags PRIVILEGED | 1 << 8 | heap / 0043 (merged) |
| func_flags HOME | 1 << 6 (check) | lexer / 0040 |

Realm `Intrinsic` enum: append at the end; rebase conflicts there are expected and trivial.

## Parallelism notes

0002, 0003, 0004 and 0005 touch disjoint areas (the only shared file is
`djs-core/src/lib.rs`, mod lines only, which rebases trivially), and none depends on
another. So they run in parallel.
