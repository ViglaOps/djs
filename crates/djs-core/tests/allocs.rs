//! Allocation counts of work whose speed is mostly the host allocator's (0224): a
//! deterministic guard where timings are too noisy for the gate. Compiling a regexp
//! once cost twice the allocations when the follow sets of `STAR` loops were computed
//! for every concatenation, whether a loop used them or not.
//!
//! The ceilings are today's counts. Lower ones are welcome (lower the ceiling with
//! them); a higher one needs a reason, and the compile benchmarks
//! (`scripts/bench.sh regexp/compile`) to show it is worth it.
//!
//! The same allocator also tracks the bytes held, for the huge-output probe (0322): a
//! builtin's Rust buffers stay within the heap's cap, so that in wasm32 (no cap, 4 GiB)
//! they end in out of memory instead of a capacity overflow or a failed allocation.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use djs_core::regexp::{Flags, compile};

struct Counting;

std::thread_local! {
    // Per thread: the test harness runs tests in parallel.
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    /// Bytes held by this thread's allocations (frees of another thread's blocks make
    /// it wrap; only differences are read) and their peak.
    static HELD: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
    /// While set: allocations that would take `HELD` past it fail, as wasm32's memory
    /// does at 4 GiB. An infallible growth then aborts the test binary, as it trapped the
    /// wasm module.
    static LIMIT: Cell<Option<isize>> = const { Cell::new(None) };
}

/// Whether an allocation of `d` more bytes is refused (see `LIMIT`).
fn refused(d: isize) -> bool {
    let over = |l: Option<isize>| l.is_some_and(|l| HELD.with(|c| c.get().0) + d > l);
    LIMIT.try_with(|l| over(l.get())).unwrap_or(false)
}

fn bump() {
    // `try_with`: allocations while the thread's locals are being torn down are not ours.
    let _ = ALLOCS.try_with(|c| c.set(c.get() + 1));
}

fn hold(d: isize) {
    let _ = HELD.try_with(|c| {
        let (held, peak) = c.get();
        c.set((held + d, peak.max(held + d)));
    });
}

// SAFETY: forwards to the system allocator; the counters do not allocate.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refused(layout.size() as isize) {
            return std::ptr::null_mut();
        }
        bump();
        hold(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        hold(-(layout.size() as isize));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if refused(size as isize - layout.size() as isize) {
            return std::ptr::null_mut();
        }
        bump();
        hold(size as isize - layout.size() as isize);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn allocations(f: impl FnOnce()) -> usize {
    let before = ALLOCS.with(Cell::get);
    f();
    ALLOCS.with(Cell::get) - before
}

fn u16s(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[test]
fn regexp_compile_allocations() {
    // The patterns of djs-bench's regexp/compile group, with their ceilings.
    let cases = [
        (r"\d+", "", 7),
        (r"[\w.+-]+@[\w-]+\.[\w.]+", "", 22),
        (r"https?://([^/\s]+)(/[^\s?#]*)?", "", 28),
        (r"(?<y>\d{4})-(?<m>\d{2})-(?<d>\d{2})", "", 32),
        // 6 since 0267: the characters of literal runs (`fox`) are one buffer of the
        // parse; compiling a pattern costs 7% fewer instructions (D3380).
        (r"\bfox\b", "i", 6),
        (r"^\s+|\s+$", "g", 15),
    ];
    let mut over = Vec::new();
    for (pattern, flags, ceiling) in cases {
        let (p, f) = (u16s(pattern), Flags::parse(&u16s(flags)).unwrap());
        let n = allocations(|| drop(compile(&p, f).unwrap()));
        if n > ceiling {
            over.push(format!(
                "/{pattern}/{flags}: {n} allocations, ceiling {ceiling}"
            ));
        }
    }
    assert!(
        over.is_empty(),
        "regexp compile allocates more:\n{}",
        over.join("\n")
    );
}

/// A VM capped at `cap` bytes that ran `src` as a Script: its completion value as
/// displayed (`throw ...` for an exception, the status if the run stopped). While it runs,
/// allocations past `limit` bytes more than it started with fail.
fn run_capped(src: &str, cap: usize, limit: usize) -> (djs_core::vm::Vm, String) {
    use djs_core::vm::VmOptions;
    let opts = VmOptions {
        memory_limit: cap,
        ..VmOptions::default()
    };
    let mut vm = djs_prelude::new_vm(opts).expect("a VM");
    let options = djs_core::compiler::CompileOptions::script("probe.js");
    let f = vm.compile(src.as_bytes(), &options).expect("compiles");
    let this = djs_core::value::Value::object(vm.global());
    vm.call(f, this, &[]).expect("starts");
    let status = limited(limit, || vm.run(u64::MAX));
    let out = match vm.outcome() {
        Some(Ok(v)) => vm.display(v),
        Some(Err(e)) => format!("throw {}", vm.display(e)),
        None => format!("{status:?}"),
    };
    (vm, out)
}

/// `f` with allocations past `limit` more bytes than now refused.
fn limited<R>(limit: usize, f: impl FnOnce() -> R) -> R {
    LIMIT.with(|l| l.set(Some(HELD.with(|c| c.get().0) + limit as isize)));
    let r = f();
    LIMIT.with(|l| l.set(None));
    r
}

const CAP: usize = 8 << 20;

/// Builtins whose result is many times their input, each made to outgrow an 8 MiB cap
/// with an input near it, its Rust allocations failing past four caps (as wasm32's
/// memory ends at 4 GiB): every one must end in the cap's out-of-memory error, or the
/// host's when its buffers find no memory, never abort on a failed allocation (0322:
/// their buffers grew with the output outside the cap, and in wasm32 without a cap past
/// `isize::MAX`, which trapped). `DJS_PROBE=text` runs the cases containing `text`.
#[test]
fn huge_outputs_end_in_out_of_memory() {
    // (Each: the expression, and whether its result is too large; the others need not
    // fail, only not abort.)
    let cases = [
        ("encodeURIComponent('\\u00e9'.repeat(5e6))", true),
        ("encodeURI('\\u00e9'.repeat(5e6))", true),
        ("escape('\\u00e9'.repeat(5e6))", true),
        ("escape('\\u20ac'.repeat(2.5e6))", true),
        ("unescape('%u20ac'.repeat(1e6))", false),
        ("decodeURIComponent('%C3%A9'.repeat(1e6))", false),
        ("'\\u00df'.repeat(5e6).toUpperCase()", true),
        ("'\\u0130'.repeat(2.5e6).toLowerCase()", true),
        ("'\\u03a3'.repeat(2.5e6).toLowerCase()", false),
        ("'\\ud800'.repeat(2.5e6).toWellFormed()", false),
        ("'\\ufdfa'.repeat(2.5e6).normalize('NFKD')", true),
        ("JSON.stringify('\\u0001'.repeat(5e6))", true),
        (
            "JSON.stringify(new Array(5e5).fill('\\u0001'.repeat(4)))",
            true,
        ),
        ("JSON.stringify(new Array(6e5).fill({ abcdefgh: 1 }))", true),
        (
            "JSON.stringify({ a: '\\u0001'.repeat(5e6) }, (k, v) => v)",
            true,
        ),
        ("new Array(1e4).fill(1).join('x'.repeat(5e6))", true),
        ("new Array(1e4).fill('a').join('x'.repeat(5e6))", true),
        ("new Array(6e5).fill('abcdefghijklmnopq').join(',')", true),
        ("[...'x'.repeat(5e6)]", true),
        ("[...'\\u20ac'.repeat(2.5e6)]", true),
        ("Array.from('\\u20ac'.repeat(2.5e6))", true),
        ("Object.keys('x'.repeat(5e6))", true),
        ("eval('[' + '1,'.repeat(2.5e6) + ']')", true),
        ("'ab'.repeat(2.5e6).replace(/a/g, 'xyzxyzxyz')", true),
        ("'ab'.repeat(2.5e6).match(/a/g)", true),
        ("'ab'.repeat(2.5e6).split(/a/)", true),
        ("[...'ab'.repeat(2.5e6).matchAll(/a/g)]", true),
        ("'xy'.repeat(2.5e6).replaceAll('x', 'abcdefgh')", true),
        ("'x'.repeat(5e6).split('')", true),
        (
            "String.fromCharCode.apply(null, new Array(8e5).fill(0x20ac))",
            false,
        ),
        ("btoa('\\u00e9'.repeat(5e6))", false),
        (
            "'\\u20ac'.repeat(2.5e6).localeCompare('\\u20ac'.repeat(9))",
            false,
        ),
    ];
    let only = std::env::var("DJS_PROBE").ok();
    let mut bad = Vec::new();
    for (expr, huge) in cases {
        if only.as_ref().is_some_and(|o| !expr.contains(o.as_str())) {
            continue;
        }
        // (An abort names its case.)
        eprintln!("probe: {expr}");
        let src = format!("try {{ {expr}; 'made' }} catch (e) {{ String(e) }}");
        let (_, out) = run_capped(&src, CAP, 4 * CAP);
        // (Or a string past the length limit.)
        let oom = matches!(
            out.as_str(),
            "InternalError: out of memory"
                | "HostOutOfMemory"
                | "RangeError: invalid string length"
        );
        if !oom && (huge || out != "made") {
            bad.push(format!("{expr}: {out}"));
        }
    }
    assert!(bad.is_empty(), "huge outputs:\n{}", bad.join("\n"));
}

/// A snapshot of a heap whose strings the host's memory cannot copy is refused, not an
/// abort, wherever the memory ends (0322: one string of 1e9 units was a failed 2 GB
/// allocation in wasm).
#[test]
fn a_snapshot_without_memory_is_refused() {
    let src = "globalThis.s = 'x'.repeat(6e6); s.indexOf('y'), 'made'";
    let (vm, out) = run_capped(src, CAP, 4 * CAP);
    assert_eq!(out, "made");
    let base = djs_core::vm::snapshot::BaseInfo::new(djs_prelude::BASE, vm.options()).unwrap();
    let mut refused = 0;
    for mib in [4, 9, 13, 20, 40] {
        if let Err(e) = limited(mib << 20, || vm.snapshot(&base)) {
            assert!(
                e.0.iter().any(|m| m.contains("out of host memory")),
                "{:?}",
                e.0
            );
            refused += 1;
        }
    }
    assert!(refused > 0 && refused < 5, "{refused} refusals");
}
