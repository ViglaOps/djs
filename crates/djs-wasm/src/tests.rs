//! Native tests of the export layer (the node tests in js/test cover the wasm build).

use super::*;

fn stage(bytes: &[u8]) {
    with(|s| s.staging = bytes.to_vec());
}

fn out() -> Vec<u8> {
    with(|s| s.out.clone())
}

fn out_text() -> String {
    String::from_utf8(out()).unwrap()
}

fn out_words() -> Vec<u32> {
    out()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

fn compile_body(vm: u32, params: &str, src: &str) -> u32 {
    let mut b = params.as_bytes().to_vec();
    b.extend_from_slice(src.as_bytes());
    stage(&b);
    vm_compile_file(vm, 1, 0, params.len(), src.len())
}

fn call(vm: u32, f: u32, args: &[u32]) {
    let b: Vec<u8> = args.iter().flat_map(|a| a.to_le_bytes()).collect();
    stage(&b);
    assert_eq!(vm_call(vm, f, 0, args.len()), 0);
}

/// The outcome of a finished body run: a body is an async function (D008), so DONE
/// hands over its promise. Returns whether it was fulfilled, and a handle to the value
/// or reason (THREW: the thrown value).
fn outcome(vm: u32, st: u32) -> (bool, u32) {
    let r = vm_result(vm);
    match st {
        status::DONE => match vm_promise_state(vm, r) {
            2 => (true, out_words()[0]),
            3 => (false, out_words()[0]),
            s => panic!("body promise state {s}"),
        },
        status::THREW => (false, r),
        st => panic!("status {st}"),
    }
}

fn display(vm: u32, h: u32) -> String {
    vm_display(vm, h);
    out_text()
}

#[test]
fn compile_and_run() {
    let vm = vm_new(0, 0);
    assert_ne!(vm, 0);
    let f = compile_body(vm, "", "return 6 * 7");
    assert_ne!(f, 0, "{}", out_text());
    call(vm, f, &[]);
    assert_eq!(vm_run(vm, 1_000_000, f64::INFINITY), status::DONE);
    let p = vm_result(vm);
    assert_eq!(vm_promise_state(vm, p), 2);
    let r = out_words()[0];
    assert_eq!(display(vm, r), "42");
    vm_handle_bits(vm, r);
    assert_eq!(out_words(), [42, 0xFFF8_0004]);
    assert_eq!(vm_result(vm), 0);
    vm_handle_free(vm, r);
    vm_free(vm);
}

#[test]
fn syntax_errors() {
    let vm = vm_new(0, 0);
    assert_eq!(compile_body(vm, "", "return )"), 0);
    assert!(out_text().starts_with("SyntaxError"), "{}", out_text());
    vm_free(vm);
}

#[test]
fn host_calls_and_fuel() {
    let vm = vm_new(0, 0);
    stage(b"log");
    let log = vm_new_host_function(vm, 7, 3);
    let console = vm_new_object(vm, 0);
    stage(b"log");
    assert_eq!(vm_define(vm, console, 3, log, 0), 0);
    let f = compile_body(
        vm,
        "console",
        "let s = 0; for (let i = 0; i < 1000; i++) s += i; console.log('sum', s); return s",
    );
    assert_ne!(f, 0, "{}", out_text());
    call(vm, f, &[console]);
    // Small fuel slices: several OUT_OF_FUEL before the host call.
    let mut slices = 0;
    let st = loop {
        let st = vm_run(vm, 100, f64::INFINITY);
        if st != status::OUT_OF_FUEL {
            break st;
        }
        slices += 1;
    };
    assert!(slices > 5);
    assert_eq!(st, status::HOST_CALL);
    let argc = vm_host_call(vm);
    assert_eq!(argc, 2);
    let w = out_words();
    assert_eq!(w[1], 7);
    // The host returns a value through the wire format: the VM continues with it.
    let id = w[0];
    assert_eq!(vm_resolve_host_call(vm, id, 1, 0), 0);
    assert_eq!(vm_resolve_host_call(vm, id, 1, 0), -1);
    loop {
        match vm_run(vm, 1_000_000, f64::INFINITY) {
            status::OUT_OF_FUEL => continue,
            st => {
                assert_eq!(st, status::DONE);
                break;
            }
        }
    }
    let (ok, r) = outcome(vm, status::DONE);
    assert!(ok);
    assert_eq!(display(vm, r), "499500");
    vm_free(vm);
}

#[test]
fn define_flags_enumerable_and_freeze() {
    let vm = vm_new(0, 0);
    let ns = vm_new_object(vm, 0);
    let one = vm_new_object(vm, 0);
    stage(b"a");
    assert_eq!(vm_define(vm, ns, 1, one, 1), 0);
    // Bit 1 freezes the object after the define (0295, D3611).
    stage(b"b");
    assert_eq!(vm_define(vm, ns, 1, one, 3), 0);
    stage(b"c");
    // A frozen object takes no new property (the define does nothing; the Sandbox never
    // asks for one).
    vm_define(vm, ns, 1, one, 1);
    let f = compile_body(
        vm,
        "ns",
        "return [Object.keys(ns).join(), Object.isFrozen(ns), Object.isFrozen(ns.a)].join(' ')",
    );
    call(vm, f, &[ns]);
    assert_eq!(vm_run(vm, 1_000_000, f64::INFINITY), status::DONE);
    let (ok, r) = outcome(vm, status::DONE);
    assert!(ok);
    assert_eq!(display(vm, r), "a,b true false");
    vm_free(vm);
}

#[test]
fn define_read_only_and_null_prototype_objects() {
    let vm = vm_new(0, 0);
    // vm_new_object's bit 0: a null prototype; vm_define's bit 2: non-writable and
    // non-configurable (0296, D3621, D3623).
    let ns = vm_new_object(vm, 1);
    let g = vm_global(vm);
    stage(b"ns");
    assert_eq!(vm_define(vm, g, 2, ns, 4), 0);
    let f = compile_body(
        vm,
        "",
        "const d = Object.getOwnPropertyDescriptor(globalThis, 'ns'); \
         let threw = false; try { ns = 1; } catch (e) { threw = e instanceof TypeError; } \
         return [Object.getPrototypeOf(ns) === null, d.writable, d.configurable, d.enumerable, threw].join(' ')",
    );
    call(vm, f, &[]);
    assert_eq!(vm_run(vm, 1_000_000, f64::INFINITY), status::DONE);
    let (ok, r) = outcome(vm, status::DONE);
    assert!(ok);
    assert_eq!(display(vm, r), "true false false false true");
    vm_free(vm);
}

#[test]
fn host_errors_are_thrown() {
    let vm = vm_new(0, 0);
    stage(b"f");
    let hf = vm_new_host_function(vm, 1, 1);
    // (No try/catch in the compiler yet: the error propagates out of the call.)
    let f = compile_body(vm, "f", "f(); return 'not reached'");
    assert_ne!(f, 0, "{}", out_text());
    call(vm, f, &[hf]);
    let st = vm_run(vm, 1_000_000, f64::INFINITY);
    if st != status::HOST_CALL {
        let r = vm_result(vm);
        panic!("status {st}: {}", display(vm, r));
    }
    vm_host_call(vm);
    let id = out_words()[0];
    stage(b"nope");
    let err = vm_new_error(vm, 1, 4);
    assert_eq!(vm_resolve_host_call(vm, id, 0, err), 0);
    let st = vm_run(vm, 1_000_000, f64::INFINITY);
    let (ok, r) = outcome(vm, st);
    assert!(!ok);
    assert_eq!(display(vm, r), "TypeError: nope");
    vm_free(vm);
}

#[test]
fn wire_values_and_images() {
    let vm = vm_new(0, 0);
    // [1, "x"] in the wire format (docs/wire.md).
    stage(&[b'D', b'J', b'W', 1, 0x20, 2, 0x07, 1, 0x10, 1, 1, b'x']);
    let v = vm_decode_wire(vm, 12);
    assert_ne!(v, 0, "{}", out_text());
    let f = compile_body(vm, "v", "return v.length + v[1]");
    call(vm, f, &[v]);
    let st = vm_run(vm, 1_000_000, f64::INFINITY);
    let (ok, r) = outcome(vm, st);
    assert!(ok);
    assert_eq!(display(vm, r), "2x");
    // Corrupt wire data is an error, not a trap.
    stage(b"DJW\x01\x99");
    assert_eq!(vm_decode_wire(vm, 5), 0);
    assert!(out_text().contains("unknown tag"));
    // The arena is the image.
    let image = with(|s| s.slot(vm).vm.bytes().to_vec());
    assert_eq!(vm_arena_len(vm), image.len());
    vm_free(vm);
}

#[test]
fn out_of_memory_is_a_thrown_error() {
    let vm = vm_new(4 << 20, 0);
    assert_ne!(vm, 0);
    let f = compile_body(vm, "", "let s = 'x'; for (;;) s += s; return s");
    call(vm, f, &[]);
    let st = loop {
        match vm_run(vm, 1_000_000, f64::INFINITY) {
            status::OUT_OF_FUEL => continue,
            st => break st,
        }
    };
    let (ok, r) = outcome(vm, st);
    assert!(!ok);
    let msg = display(vm, r);
    assert!(
        msg.contains("out of memory") || msg.contains("RangeError"),
        "{msg}"
    );
    vm_free(vm);
    // A cap too small for the realm.
    assert_eq!(vm_new(1024, 0), 0);
}

#[test]
fn strings_written_in_place() {
    let vm = vm_new(0, 0);
    let text = format!("{{\"k\": \"{}\"}}", "x".repeat(3000));
    let h = vm_string_reserve(vm, text.len() as u32, 0);
    assert_ne!(h, 0);
    // The host's view: vm_arena_ptr + the value's offset + the data offset.
    vm_handle_bits(vm, h);
    let off = out_words()[0] + 16;
    with(|s| {
        let a = s.slot(vm).vm.heap_mut().arena_mut();
        a.slice_mut(off, text.len() as u32)
            .copy_from_slice(text.as_bytes());
    });
    // Survives a collection; reads, hashes and parses like any string.
    assert_eq!(vm_collect(vm), 0);
    let f = compile_body(
        vm,
        "s",
        "const o = {[s]: 1}; return [s.length, JSON.parse(s).k.length, o[s.slice(0)], s === '' + s].join()",
    );
    call(vm, f, &[h]);
    let st = vm_run(vm, 1_000_000, f64::INFINITY);
    let (ok, r) = outcome(vm, st);
    assert!(ok, "{}", display(vm, r));
    assert_eq!(display(vm, r), format!("{},3000,1,true", text.len()));
    assert_eq!(vm_string_reserve(vm, u32::MAX, 0), 0);
    assert_eq!(vm_string_reserve(vm, u32::MAX, 1), 0);
    // A two-byte string: UTF-16LE units, at the same data offset.
    let units: Vec<u16> = "→ größe 日本語 ".repeat(200).encode_utf16().collect();
    let h = vm_string_reserve(vm, units.len() as u32, 1);
    assert_ne!(h, 0);
    vm_handle_bits(vm, h);
    let off = out_words()[0] + 16;
    with(|s| {
        let a = s.slot(vm).vm.heap_mut().arena_mut();
        let data = a.slice_mut(off, 2 * units.len() as u32);
        for (i, u) in units.iter().enumerate() {
            data[2 * i..2 * i + 2].copy_from_slice(&u.to_le_bytes());
        }
    });
    assert_eq!(vm_collect(vm), 0);
    let f = compile_body(
        vm,
        "s",
        "return [s.length, s.indexOf('日本語'), s.split('→').length, s.slice(2, 7)].join()",
    );
    call(vm, f, &[h]);
    let st = vm_run(vm, 1_000_000, f64::INFINITY);
    let (ok, r) = outcome(vm, st);
    assert!(ok, "{}", display(vm, r));
    assert_eq!(display(vm, r), format!("{},8,201,größe", units.len()));
    vm_free(vm);
}

#[test]
fn abort_after_out_of_fuel() {
    let vm = vm_new(0, 0);
    let f = compile_body(vm, "", "for (;;) {}");
    assert_ne!(f, 0);
    call(vm, f, &[]);
    assert_eq!(vm_run(vm, 1000, f64::INFINITY), status::OUT_OF_FUEL);
    vm_abort(vm);
    assert_eq!(vm_run(vm, 1000, f64::INFINITY), status::IDLE);
    let g = compile_body(vm, "", "return 6 * 7");
    call(vm, g, &[]);
    assert_eq!(vm_run(vm, 1_000_000, f64::INFINITY), status::DONE);
    vm_free(vm);
}

/// The base a VM starts from (the module's coded base, decoded) is the image of a realm
/// built here: what `vm_new_compiled` (feature `compiled-prelude`) makes, built directly,
/// so that the default test run checks it. `prepare_base_image` leaves the canonical
/// image; a collection after it would not (the first collection after a canonical image
/// is full and resets `Roots::MINORS`, D2045), which is why the test with one failed.
#[test]
fn base_equals_a_compiled_realm() {
    let base = vm_new(0, 0);
    let mut compiled = Vm::new(options(0)).unwrap();
    compiled.prepare_base_image().unwrap();
    assert!(with(|s| s.slot(base).vm.bytes() == compiled.bytes()));
    vm_free(base);
}

#[test]
fn async_host_calls() {
    let vm = vm_new(0, 0);
    stage(b"tool");
    let tool = vm_new_async_host_function(vm, 3, 4);
    assert_ne!(tool, 0);
    let f = compile_body(vm, "tool", "return Promise.all([tool(1), tool(2)])");
    call(vm, f, &[tool]);
    assert_eq!(vm_run(vm, 1_000_000, f64::INFINITY), status::IDLE);
    assert_eq!(vm_new_host_calls(vm), 2);
    let ids = out_words();
    assert_eq!(vm_new_host_calls(vm), 0);
    for (k, &id) in ids.iter().enumerate().rev() {
        assert_eq!(vm_host_call_info(vm, id), 1);
        let w = out_words();
        assert_eq!(w[..2], [id, 3]);
        assert_eq!(w[4..6], [k as u32 + 1, 0xFFF8_0004]);
        // (k + 1) * 10 in the wire format: an int8 number.
        stage(&[b'D', b'J', b'W', 1, 0x07, (k as u8 + 1) * 10]);
        let v = vm_decode_wire(vm, 6);
        assert_eq!(vm_resolve_host_call(vm, id, 1, v), 0);
        vm_handle_free(vm, v);
    }
    assert_eq!(
        vm_resolve_host_call(vm, ids[0], 1, 0),
        -1,
        "already resolved"
    );
    assert_eq!(vm_run(vm, 1_000_000, f64::INFINITY), status::DONE);
    let p = vm_result(vm);
    assert_eq!(vm_promise_state(vm, p), 2);
    let r = out_words()[0];
    assert_eq!(display(vm, r), "[10,20]");
    assert_eq!(vm_promise_state(vm, r), 0);
    vm_free(vm);
}

/// D1670: async results wait in the inbox and apply one at a time with their own clock.
#[test]
fn host_results_with_a_clock() {
    let vm = vm_new(0, 0);
    stage(b"tool");
    let tool = vm_new_async_host_function(vm, 3, 4);
    let f = compile_body(
        vm,
        "tool",
        "const t = []; await Promise.all([tool(1).then(() => t.push(Date.now())), tool(2).then(() => t.push(Date.now()))]); return t.join()",
    );
    call(vm, f, &[tool]);
    assert_eq!(vm_run(vm, 1_000_000, f64::INFINITY), status::IDLE);
    assert_eq!(vm_new_host_calls(vm), 2);
    let ids = out_words();
    assert_eq!(vm_resolve_host_call_at(vm, ids[0], 1, 0, 1000.0), 0);
    assert_eq!(vm_resolve_host_call_at(vm, ids[1], 1, 0, 2000.0), 0);
    assert_eq!(vm_run(vm, 1_000_000, f64::INFINITY), status::DONE);
    let p = vm_result(vm);
    assert_eq!(vm_promise_state(vm, p), 2);
    assert_eq!(display(vm, out_words()[0]), "1000,2000");
    vm_free(vm);
}

/// D1730: the canonical hash, unchanged by a collection, and the VM untouched by it.
#[test]
fn canonical_hash() {
    let vm = vm_new(0, 0);
    let f = compile_body(
        vm,
        "",
        "globalThis.a = []; for (let i = 0; i < 1000; i++) a.push({ i }); return 1",
    );
    call(vm, f, &[]);
    assert_eq!(vm_run(vm, 1_000_000, f64::INFINITY), status::DONE);
    vm_handle_free(vm, vm_result(vm));
    let bytes = |vm| with(|s| s.slot(vm).vm.bytes().to_vec());
    let before = bytes(vm);
    assert_eq!(vm_canonical_hash(vm), 0);
    let h = out_words();
    assert!(before == bytes(vm));
    assert_eq!(vm_collect(vm), 0);
    assert_eq!(vm_canonical_hash(vm), 0);
    assert_eq!(out_words(), h);
    vm_free(vm);
}

/// D1680: the weak-reference modes.
#[test]
fn weak_ref_modes() {
    for (mode, want) in [(0, "function,1"), (1, "function,1")] {
        let vm = vm_new(0, 0);
        assert_eq!(vm_set_weak_refs(vm, mode), 0);
        let f = compile_body(
            vm,
            "",
            "return [typeof WeakRef, typeof WeakRef === 'function' ? new WeakRef({ a: 1 }).deref().a : undefined].join()",
        );
        call(vm, f, &[]);
        let st = vm_run(vm, 1_000_000, f64::INFINITY);
        let (ok, r) = outcome(vm, st);
        assert!(ok);
        assert_eq!(display(vm, r), want, "mode {mode}");
        vm_free(vm);
    }
    let vm = vm_new(0, 0);
    assert_eq!(vm_set_weak_refs(vm, 2), -1);
    vm_free(vm);
}

#[test]
fn host_clock() {
    let vm = vm_new(0, 0);
    vm_set_now(vm, 1_646_177_400_000.0);
    vm_set_time_zone_offset(vm, 120);
    let f = compile_body(
        vm,
        "",
        "const d = new Date(); return d.toISOString() + ' ' + d.getHours()",
    );
    call(vm, f, &[]);
    let st = vm_run(vm, 1_000_000, f64::INFINITY);
    let (ok, r) = outcome(vm, st);
    assert!(ok);
    assert_eq!(display(vm, r), "2022-03-01T23:30:00.000Z 1");
    vm_free(vm);
}

#[test]
fn unhandled_rejections() {
    let vm = vm_new(0, 0);
    let f = compile_body(
        vm,
        "",
        "Promise.reject(1); const p = Promise.reject(2); p.catch(() => {}); Promise.reject(new TypeError('t')); return 0",
    );
    call(vm, f, &[]);
    assert_eq!(vm_run(vm, 1_000_000, f64::INFINITY), status::DONE);
    assert_eq!(vm_take_unhandled_rejections(vm), 2);
    let hs = out_words();
    assert_eq!(display(vm, hs[0]), "1");
    assert_eq!(display(vm, hs[1]), "TypeError: t");
    assert_eq!(vm_take_unhandled_rejections(vm), 0);
    vm_free(vm);
}

/// 0048: goal bit 2 compiles TypeScript; without it, types are syntax errors.
#[test]
fn typescript_goal() {
    let vm = vm_new(0, 0);
    let src = "enum E { A = 2 } const x: number = E.A as number; return x * 21";
    stage(src.as_bytes());
    assert_eq!(vm_compile_file(vm, 1, 0, 0, src.len()), 0);
    assert!(out_text().starts_with("SyntaxError"), "{}", out_text());
    stage(src.as_bytes());
    let f = vm_compile_file(vm, 3, 0, 0, src.len());
    assert_ne!(f, 0, "{}", out_text());
    call(vm, f, &[]);
    let st = vm_run(vm, 1_000_000, f64::INFINITY);
    let (ok, h) = outcome(vm, st);
    assert!(ok);
    assert_eq!(display(vm, h), "42");
    vm_handle_free(vm, h);
    vm_handle_free(vm, f);
    vm_free(vm);
}

/// 0049: `vm_compile_file` names the code in stack traces; `vm_set_random_seed` reseeds
/// `Math.random` reproducibly; `djs_build_hash` is the image build hash.
#[test]
fn file_names_seeds_and_build_hash() {
    let vm = vm_new(0, 0);
    let (name, src) = ("codemode.js", "\nreturn new Error('x').stack");
    let mut b = name.as_bytes().to_vec();
    b.extend_from_slice(src.as_bytes());
    stage(&b);
    let f = vm_compile_file(vm, 1, name.len(), 0, src.len());
    assert_ne!(f, 0, "{}", out_text());
    call(vm, f, &[]);
    let st = vm_run(vm, 1_000_000, f64::INFINITY);
    let (ok, h) = outcome(vm, st);
    assert!(ok);
    assert!(
        display(vm, h).contains("codemode.js:2"),
        "{}",
        display(vm, h)
    );
    vm_handle_free(vm, h);
    vm_handle_free(vm, f);

    stage(name.as_bytes());
    assert!(vm_compile_file(vm, 1, name.len(), 0, 0) > 0);
    let bad = "a b";
    let mut b = name.as_bytes().to_vec();
    b.extend_from_slice(bad.as_bytes());
    stage(&b);
    assert_eq!(vm_compile_file(vm, 1, name.len(), 0, bad.len()), 0);
    assert!(out_text().starts_with("SyntaxError"), "{}", out_text());

    let draw = |vm: u32| {
        let f = compile_body(vm, "", "return Math.random()");
        call(vm, f, &[]);
        let st = vm_run(vm, 1_000_000, f64::INFINITY);
        let (_, h) = outcome(vm, st);
        let text = display(vm, h);
        vm_handle_free(vm, h);
        vm_handle_free(vm, f);
        text
    };
    vm_set_random_seed(vm, 7, 1);
    let first = draw(vm);
    let other = vm_new(0, 0);
    vm_set_random_seed(other, 7, 1);
    assert_eq!(draw(other), first);
    vm_set_random_seed(other, 8, 1);
    assert_ne!(draw(other), first);
    assert_eq!(djs_build_hash(), djs_core::vm::BUILD_HASH);
    vm_free(vm);
    vm_free(other);
}

/// The base image of an instance (D2252): decoded at its first use, or injected by a
/// host that decoded it in another instance. Each test thread is a fresh "instance"
/// (the state is thread-local).
fn in_instance<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(f).join().unwrap()
}

/// The instance's base, decoded now (a copy).
fn base_copy() -> Vec<u8> {
    let p = djs_base_ptr();
    unsafe { std::slice::from_raw_parts(p as *const u8, djs_base_len()) }.to_vec()
}

#[test]
fn base_is_decoded_or_injected() {
    let decoded: Vec<u8> = in_instance(base_copy);
    assert_eq!(decoded.len(), djs_prelude::base_len());
    // A second instance takes the host's copy and never decodes; the first VM takes it as
    // its arena (D2060; that the bytes are not copied, js/test/base.test.ts checks in
    // wasm, where the page allocator grows them in place: here the system allocator may
    // move them).
    let copy = decoded.clone();
    let (ok, vm) = in_instance(move || {
        let p = djs_base_inject_ptr(copy.len());
        assert_ne!(p, 0);
        unsafe { std::ptr::copy_nonoverlapping(copy.as_ptr(), p as *mut u8, copy.len()) };
        let ok = djs_base_inject();
        assert!(BASE.with(|b| b.borrow().is_some()));
        let vm = vm_new(0, 0);
        assert!(BASE.with(|b| b.borrow().is_none()), "taken by the VM");
        (ok, vm)
    });
    assert_eq!(ok, 1);
    assert_ne!(vm, 0);
    // A wrong length gets no room; another base is refused and the instance decodes. The
    // check is of identity, by a sample of the bytes (D3271): here a byte of the roots.
    let mut bad = decoded.clone();
    bad[40] ^= 1;
    let expect = decoded.clone();
    in_instance(move || {
        assert_eq!(djs_base_inject_ptr(bad.len() - 1), 0);
        let p = djs_base_inject_ptr(bad.len());
        unsafe { std::ptr::copy_nonoverlapping(bad.as_ptr(), p as *mut u8, bad.len()) };
        assert_eq!(djs_base_inject(), 0);
        assert_eq!(djs_base_inject(), 0, "nothing left to take");
        assert_eq!(base_copy(), expect);
        // The base is set now: no more injection.
        assert_eq!(djs_base_inject_ptr(expect.len()), 0);
    });
}

#[test]
fn vms_take_the_decoded_base_as_their_arena() {
    // D2060: the decoded base becomes the first VM's arena; a second VM decodes it anew
    // and the instance keeps that copy; all VMs start from the same bytes.
    let expect = in_instance(base_copy);
    in_instance(move || {
        djs_base_ptr();
        let a = vm_new(0, 0);
        assert!(BASE.with(|b| b.borrow().is_none()), "taken by the VM");
        let b = vm_new(0, 0);
        assert_ne!(b, 0);
        assert_ne!(vm_arena_ptr(b), vm_arena_ptr(a));
        // From the second VM on, the instance keeps a decoded base and copies it.
        let kept = djs_base_ptr();
        assert_ne!(kept, vm_arena_ptr(b));
        assert_eq!(djs_base_ptr(), kept, "kept, not decoded again");
        for vm in [a, b] {
            let bytes = unsafe {
                std::slice::from_raw_parts(vm_arena_ptr(vm) as *const u8, vm_arena_len(vm))
            };
            assert_eq!(bytes, &expect[..]);
        }
        assert_eq!(base_copy(), expect);
        for vm in [a, b] {
            vm_free(vm);
        }
    });
}

/// D2304: `vm_new`'s frozen builtins flag, and the flag-less default.
#[test]
fn frozen_builtins_flag() {
    let src = "'use strict'; const o = {}; o.toString = () => 'own'; \
               let r; try { Array.prototype.x = 1; r = 'added'; } catch (e) { r = e.constructor.name; } \
               return [Object.isFrozen(Array.prototype), String(o), r].join()";
    for (flags, want) in [
        (0, "false,own,added"),
        (VM_FROZEN_BUILTINS, "true,own,TypeError"),
    ] {
        let vm = vm_new(0, flags);
        assert_ne!(vm, 0);
        let f = compile_body(vm, "", src);
        call(vm, f, &[]);
        let st = vm_run(vm, 1_000_000, f64::INFINITY);
        let (ok, r) = outcome(vm, st);
        assert!(ok);
        assert_eq!(display(vm, r), want, "flags {flags}");
        vm_free(vm);
    }
    assert_eq!(vm_new(0, 2), 0);
}

#[test]
fn ops_table_matches_the_js_host() {
    // js/src/abi.ts numbers the operations of `djs` the same way (D3320).
    let src = include_str!("../../../js/src/abi.ts");
    let start = src.find("export const OPS = [").expect("OPS in abi.ts");
    let list = &src[start..start + src[start..].find("] as const").expect("end of OPS")];
    let names: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    assert_eq!(names, OPS);
    // Each operation is reachable through `djs` and known to `djs_has` (here: the native
    // build's features).
    assert_eq!(djs(0, 0, 0, 0, 0, 0, 0, 0.0), ABI_VERSION);
    let has = OPS.iter().position(|&n| n == "djs_has").unwrap() as u32;
    assert_eq!(djs(has, has, 0, 0, 0, 0, 0, 0.0), 1);
    assert_eq!(djs(has, OPS.len() as u32, 0, 0, 0, 0, 0, 0.0), 0);
}

#[test]
fn signed_ops_match_the_js_host() {
    // abi.ts reads every result as unsigned except those of the operations returning i32
    // (0318: pointers past 2 GiB came out negative).
    let src = include_str!("../../../js/src/abi.ts");
    let start = src
        .find("export const SIGNED_OPS")
        .expect("SIGNED_OPS in abi.ts");
    let list = &src[start..start + src[start..].find("];").expect("end of SIGNED_OPS")];
    let mut js: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    js.sort();
    let lib = include_str!("lib.rs");
    let mut rust: Vec<&str> = OPS
        .iter()
        .copied()
        .filter(|op| {
            // (`djs_has` is the macro's, a u32.)
            let Some(at) = lib.find(&format!("pub extern \"C\" fn {op}(")) else {
                assert_eq!(*op, "djs_has", "{op} in lib.rs");
                return false;
            };
            let sig = &lib[at..at + lib[at..].find('{').unwrap()];
            sig.trim_end().ends_with("-> i32")
        })
        .collect();
    rust.sort();
    assert_eq!(js, rust);
}
