//! The host's interrupt poll stops a run (0320): in a bytecode loop, in a native
//! builtin's loop and inside one long leaf call, from another thread. The call is
//! abandoned and the VM stays usable.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use djs_core::compiler::CompileOptions;
use djs_core::value::Value;
use djs_core::vm::{Status, Vm, VmOptions};

fn start(vm: &mut Vm, src: &str) {
    let f = vm
        .compile(src.as_bytes(), &CompileOptions::script("interrupt.js"))
        .unwrap();
    vm.call(f, Value::object(vm.global()), &[]).unwrap();
}

#[test]
fn an_interrupt_stops_a_run_anywhere() {
    let mut vm = djs_prelude::new_vm(VmOptions::default()).unwrap();
    static FLAG: AtomicBool = AtomicBool::new(false);
    let flag = &FLAG;
    vm.set_interrupt(Some(|| FLAG.load(Ordering::Relaxed)));
    start(
        &mut vm,
        "globalThis.a = []; for (let i = 0; i < 200000; i++) a.push((i * 7919) % 200003); \
         globalThis.s = 'abc,'.repeat(500000); s.indexOf('!');",
    );
    assert!(matches!(vm.run(u64::MAX), Status::Done(_)));
    for op in [
        "for (;;) {}",
        "for (;;) a.sort()",
        "for (;;) s.split(',')",
        "for (;;) a.map((x) => x + 1)",
    ] {
        start(&mut vm, op);
        flag.store(false, Ordering::Relaxed);
        let setter = {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                flag.store(true, Ordering::Relaxed);
                Instant::now()
            })
        };
        // One run with all the fuel there is: only the interrupt ends it.
        let st = vm.run(u64::MAX);
        let stopped = Instant::now();
        let set = setter.join().unwrap();
        assert_eq!(st, Status::OutOfFuel, "{op}");
        assert!(vm.interrupted(), "{op}");
        let late = stopped.saturating_duration_since(set);
        eprintln!("{op:<32} stopped {late:?} after the flag");
        assert!(late < Duration::from_millis(200), "{op}: {late:?}");
        // The call is abandoned; the VM goes on.
        flag.store(false, Ordering::Relaxed);
        start(&mut vm, "a.length + 1");
        match vm.run(u64::MAX) {
            Status::Done(v) => assert_eq!(v.as_int(), Some(200001)),
            st => panic!("{st:?}"),
        }
        assert!(!vm.interrupted());
    }
}
