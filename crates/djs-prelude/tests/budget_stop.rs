//! A leaf call stops at the end of the run's fuel budget (0319): `Vm::run_metered`'s
//! `left` is the fuel the run has in all, and a builtin whose work would pass it (a
//! sort, a split, `JSON.parse`) stops inside, wherever the slices end. The run is then
//! out of fuel with exactly `left` used, the call is abandoned, and what the leaf did
//! so far stays: the same for every slicing of the same budget, with or without the
//! tier-0 loop and under GC stress.

use djs_core::compiler::CompileOptions;
use djs_core::value::Value;
use djs_core::vm::{ExecOptions, Status, Vm, VmOptions};

/// `(name, setup, op)`: the setup makes globals (no budget), the op runs under one.
const CASES: &[(&str, &str, &str)] = &[
    ("sort numbers", NUMS, "a.sort();"),
    (
        "sort strings",
        "globalThis.a = Array.from({length: 3000}, (_, i) => 'w' + (i * 7919 % 3011));",
        "a.sort();",
    ),
    ("toSorted", NUMS, "globalThis.b = a.toSorted();"),
    ("split('')", STR, "globalThis.b = s.split('');"),
    (
        "split(',')",
        "globalThis.s = 'abc,'.repeat(5000);",
        "globalThis.b = s.split(',');",
    ),
    (
        "JSON.parse",
        "globalThis.s = '[' + '12345,'.repeat(5000) + '1]';",
        "globalThis.b = JSON.parse(s);",
    ),
    ("JSON.stringify", NUMS, "globalThis.b = JSON.stringify(a);"),
    (
        "repeat",
        "",
        "globalThis.b = 'xy'.repeat(2e5).charCodeAt(3);",
    ),
    ("join", NUMS, "globalThis.b = a.join(',');"),
    ("indexOf", STR, "globalThis.b = s.indexOf('!');"),
    ("replaceAll", STR, "globalThis.b = s.replaceAll('b', 'xx');"),
    ("splice", NUMS, "a.splice(1, 0, 1, 2, 3);"),
    (
        "Object.entries",
        "globalThis.o = {}; for (let i = 0; i < 2000; i++) o['k' + i] = i;",
        "globalThis.b = Object.entries(o);",
    ),
    (
        "padStart",
        "",
        "globalThis.b = 'x'.padStart(2e5).charCodeAt(3);",
    ),
    ("fill", NUMS, "a.fill(7);"),
    ("new Set", NUMS, "globalThis.b = new Set(a);"),
    (
        "Object.keys",
        "globalThis.o = {}; for (let i = 0; i < 2000; i++) o['k' + i] = i;",
        "globalThis.b = Object.keys(o);",
    ),
    (
        "typed sort",
        "globalThis.t = new Float64Array(3000); for (let i = 0; i < 3000; i++) t[i] = (i * 7919) % 3011;",
        "t.sort();",
    ),
];

const NUMS: &str = "globalThis.a = []; for (let i = 0; i < 3000; i++) a.push((i * 7919) % 3011);";
const STR: &str = "globalThis.s = 'abc'.repeat(10000); s.indexOf('!');";

fn vm(hot: bool, gc_stress: bool) -> Vm {
    let opts = VmOptions {
        exec: ExecOptions {
            hot_loop: hot,
            gc_stress,
            ..ExecOptions::default()
        },
        ..VmOptions::default()
    };
    djs_prelude::new_vm(opts).unwrap()
}

fn start(vm: &mut Vm, src: &str) {
    let f = vm
        .compile(src.as_bytes(), &CompileOptions::script("budget.js"))
        .unwrap();
    vm.call(f, Value::object(vm.global()), &[]).unwrap();
}

fn finish(vm: &mut Vm, what: &str) {
    match vm.run(u64::MAX) {
        Status::Done(_) => {}
        Status::Threw(e) => panic!("{what}: {}", vm.display(e)),
        st => panic!("{what}: {st:?}"),
    }
}

/// How a budgeted run ended: its fuel used in all, whether a leaf stopped at the
/// budget, and the canonical hash of the heap afterwards.
#[derive(Debug, PartialEq)]
struct End {
    used: u64,
    in_leaf: bool,
    done: bool,
    hash: u64,
}

/// Runs `op` after `setup` with `budget` fuel, in slices of `slice`.
fn budgeted(setup: &str, op: &str, budget: u64, slice: u64, hot: bool, gc: bool) -> End {
    let mut vm = vm(hot, gc);
    start(&mut vm, setup);
    finish(&mut vm, "setup");
    start(&mut vm, op);
    let mut used = 0;
    loop {
        let left = budget - used;
        let (st, n) = vm.run_metered(slice.min(left), left);
        used += n;
        match st {
            Status::OutOfFuel if vm.ended_at_budget() => {
                assert_eq!(used, budget, "a stop in a leaf uses the budget");
                break;
            }
            Status::OutOfFuel if used >= budget => {
                vm.abort();
                break;
            }
            Status::OutOfFuel => {}
            Status::Done(_) => {
                return End {
                    used,
                    in_leaf: false,
                    done: true,
                    hash: vm.canonical_hash().unwrap(),
                };
            }
            st => panic!("{st:?}"),
        }
    }
    End {
        used,
        in_leaf: vm.ended_at_budget(),
        done: false,
        hash: vm.canonical_hash().unwrap(),
    }
}

/// The fuel of `op` after `setup`, unbudgeted.
fn cost(setup: &str, op: &str) -> u64 {
    let mut vm = vm(true, false);
    start(&mut vm, setup);
    finish(&mut vm, "setup");
    start(&mut vm, op);
    let (st, used) = vm.run_metered(u64::MAX, u64::MAX);
    assert!(matches!(st, Status::Done(_)), "{st:?}");
    used
}

#[test]
fn leaf_calls_stop_at_the_budget() {
    for &(name, setup, op) in CASES {
        let full = cost(setup, op);
        // Ends in the op's leaf: most of its fuel is the leaf's work.
        let budget = full * 2 / 3;
        let one = budgeted(setup, op, budget, u64::MAX, true, false);
        eprintln!("{name:<16} {full:>9} fuel; budget {budget:>9}: {one:?}");
        if std::env::var("SURVEY").is_ok() {
            continue;
        }
        assert!(!one.done, "{name}");
        assert!(one.in_leaf, "{name}: stopped in a leaf");
        for (slice, hot, gc) in [(997, true, false), (4999, false, false), (1999, true, true)] {
            assert_eq!(
                budgeted(setup, op, budget, slice, hot, gc),
                one,
                "{name} slice {slice} hot {hot} gc {gc}"
            );
        }
    }
}

/// The wall time from the start of a budgeted op to its stop (diagnostic:
/// `LAT_SETUP=.. LAT_OP=.. LAT_LEFT=1000 cargo test --release -p djs-prelude --test
/// budget_stop -- --ignored --nocapture latency`).
#[test]
#[ignore = "diagnostic"]
fn latency() {
    let setup = std::env::var("LAT_SETUP").unwrap_or_default();
    let op = std::env::var("LAT_OP").unwrap_or_default();
    let left: u64 = std::env::var("LAT_LEFT").map_or(1000, |v| v.parse().unwrap());
    let cap: usize = std::env::var("LAT_CAP").map_or(1 << 30, |v| v.parse().unwrap());
    let mut vm = djs_prelude::new_vm(VmOptions {
        memory_limit: cap,
        exec: ExecOptions {
            hot_loop: std::env::var("LAT_COLD").is_err(),
            ..ExecOptions::default()
        },
        ..VmOptions::default()
    })
    .unwrap();
    start(&mut vm, &setup);
    finish(&mut vm, "setup");
    vm.collect().unwrap();
    start(&mut vm, &op);
    let t = std::time::Instant::now();
    let (st, used) = vm.run_metered(left, left);
    eprintln!(
        "{:?} used {used} in leaf {} after {:?}",
        st,
        vm.ended_at_budget(),
        t.elapsed()
    );
}
