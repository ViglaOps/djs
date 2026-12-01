//! E2: images, instances and reset.

use djs_embed::{Data, Error, HostFn, Image, Limits, Source};

use crate::{call, image, instance};

#[test]
fn instances_start_in_the_image_state_and_share_nothing() {
    let img = image("let n = 0; function bump() { return ++n; }");
    let mut a = img.instantiate(Limits::default()).unwrap();
    let mut b = img.instantiate(Limits::default()).unwrap();
    assert_eq!(call(&mut a, "bump").unwrap(), 1.into());
    assert_eq!(call(&mut a, "bump").unwrap(), 2.into());
    assert_eq!(call(&mut b, "bump").unwrap(), 1.into());
    a.reset().unwrap();
    assert_eq!(call(&mut a, "bump").unwrap(), 1.into());
}

#[test]
fn images_are_shared_across_threads() {
    let img = image("function f(x) { return x * 2; }");
    let handles: Vec<_> = (0..4)
        .map(|t| {
            let img = img.clone();
            std::thread::spawn(move || {
                let mut i = img.instantiate(Limits::default()).unwrap();
                i.call("f", &[(t as f64).into()], |_| Ok(())).unwrap()
            })
        })
        .collect();
    let out: Vec<Data> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(out, [0.into(), 2.into(), 4.into(), 6.into()]);
}

#[test]
fn instances_move_between_threads() {
    let mut i = instance("let n = 0; function bump() { return ++n; }");
    call(&mut i, "bump").unwrap();
    let mut i = std::thread::spawn(move || {
        call(&mut i, "bump").unwrap();
        i
    })
    .join()
    .unwrap();
    assert_eq!(call(&mut i, "bump").unwrap(), 3.into());
}

#[test]
fn setup_order_globals_and_frozen_builtins() {
    let img = Image::builder()
        .host_fn(HostFn::sync(7, "hostLog"))
        .global("config", Data::object([("limit", Data::from(3))]))
        .source(Source::script("a.js", "var fromA = typeof hostLog + ':' + config.limit;"))
        .source(Source::script("b.js", "function get() { return fromA; }\n\
             function patch() { try { Array.prototype.push = null; } catch (e) { return e.name; } }"))
        .build()
        .unwrap();
    let mut i = img.instantiate(Limits::default()).unwrap();
    assert_eq!(call(&mut i, "get").unwrap(), "function:3".into());
    // Frozen builtins: the assignment is refused.
    assert_eq!(call(&mut i, "patch").unwrap(), "TypeError".into());
    assert_eq!(img.host_fns(), [HostFn::sync(7, "hostLog")]);
    assert!(img.size() > 10_000);
    let open = Image::builder()
        .frozen_builtins(false)
        .source(Source::script(
            "b.js",
            "function patch() { Array.prototype.x = 1; return [].x; }",
        ))
        .build()
        .unwrap();
    let mut i = open.instantiate(Limits::default()).unwrap();
    assert_eq!(call(&mut i, "patch").unwrap(), 1.into());
}

#[test]
fn setup_failures() {
    let err = |src: &str| {
        Image::builder()
            .host_fn(HostFn::sync(1, "h"))
            .source(Source::script("bad.js", src))
            .build()
            .unwrap_err()
    };
    match err("let = ;") {
        Error::Syntax { source, message } => {
            assert_eq!(source, "bad.js");
            assert!(message.contains("1:"), "{message}");
        }
        e => panic!("{e:?}"),
    }
    match err("throw new TypeError('no')") {
        Error::Exception(e) => assert_eq!(e.message, "TypeError: no"),
        e => panic!("{e:?}"),
    }
    assert!(matches!(err("h()"), Error::Usage(_)));
    let spin = Image::builder()
        .fuel(10_000)
        .source(Source::script("spin.js", "for (;;) {}"))
        .build();
    assert_eq!(spin.unwrap_err(), Error::OutOfFuel { budget: 10_000 });
}

#[test]
fn the_clock_is_the_hosts() {
    let mut i = instance("function now() { return Date.now(); }");
    assert_eq!(call(&mut i, "now").unwrap(), 0.into());
    i.set_now(1.5e12).unwrap();
    assert_eq!(call(&mut i, "now").unwrap(), 1.5e12.into());
}

#[test]
fn performance_times_the_call_from_its_start() {
    let mut i = instance(
        "function t() { return [performance.timeOrigin, performance.now(), Date.now()].join(); }\n\
         function later() { return performance.now(); }",
    );
    i.set_now(1.5e12 + 0.25).unwrap();
    assert_eq!(
        call(&mut i, "t").unwrap(),
        "1500000000000.25,0,1500000000000".into()
    );
    // The clock the host sets between steps moves it; the origin stays the call's start.
    i.start("later", &[]).unwrap();
    i.set_now(1.5e12 + 1000.75).unwrap();
    assert_eq!(i.step().unwrap(), djs_embed::Step::Done);
    assert_eq!(i.result().unwrap().to_data().unwrap(), 1000.5.into());
}

#[test]
fn reset_keeps_the_grown_heap_until_shrunk() {
    let img = image(
        "function big(n) { return 'x'.repeat(n).split('').length; }\n\
         function small() { return 1; }",
    );
    let mut i = img.instantiate(Limits::default()).unwrap();
    let fresh = i.heap_size();
    assert!(i.heap_used() <= fresh);
    assert_eq!(i.heap_used(), img.size());
    let out = i.call("big", &[(1u32 << 20).into()], |_| Ok(())).unwrap();
    assert_eq!(out, Data::from(f64::from(1u32 << 20)));
    i.reset().unwrap();
    let grown = i.heap_size();
    assert!(grown > 4 << 20, "{grown}");
    assert_eq!(i.heap_used(), img.size());
    i.shrink_heap(0).unwrap();
    assert!(i.heap_size() < grown / 4, "{} of {grown}", i.heap_size());
    assert!(i.heap_size() >= i.heap_used());
    // Works as before, and grows again when it needs to.
    assert_eq!(call(&mut i, "small").unwrap(), 1.into());
    i.call("big", &[(1u32 << 20).into()], |_| Ok(())).unwrap();
    assert!(i.heap_size() > 4 << 20);
}

#[test]
fn dynamic_code_can_be_turned_off() {
    const SRC: &str = "function viaEval() { return eval('1 + 1'); }\n\
        function viaFunction() { return new Function('return 2')(); }\n\
        function viaPrototype() { return (function () {}).constructor('return 2')(); }\n\
        function viaAsync() { return (async function () {}).constructor('return 2'); }\n\
        function viaGenerator() { return (function* () {}).constructor('yield 2'); }\n\
        function viaAsyncGenerator() { return (async function* () {}).constructor('yield 2'); }\n\
        function notSource() { return eval(42); }\n\
        function caught() { try { eval('1'); } catch (e) { return e.name; } }";
    // On by default.
    let mut on = instance(SRC);
    assert_eq!(call(&mut on, "viaEval").unwrap(), 2.into());
    assert_eq!(call(&mut on, "viaFunction").unwrap(), 2.into());
    assert_eq!(call(&mut on, "viaPrototype").unwrap(), 2.into());

    let off = Image::builder()
        .dynamic_code(false)
        .source(Source::script("t.js", SRC))
        .build()
        .unwrap();
    let mut i = off.instantiate(Limits::default()).unwrap();
    // Every way to the compiler: the global, the constructor, and the constructors that
    // are reachable only through a function's prototype chain.
    for f in [
        "viaEval",
        "viaFunction",
        "viaPrototype",
        "viaAsync",
        "viaGenerator",
        "viaAsyncGenerator",
    ] {
        match call(&mut i, f) {
            Err(Error::Exception(e)) => {
                assert!(e.message.starts_with("EvalError: "), "{f}: {}", e.message)
            }
            other => panic!("{f}: {other:?}"),
        }
    }
    // `eval` of a non-string compiles nothing, and the error is an ordinary exception.
    assert_eq!(call(&mut i, "notSource").unwrap(), 42.into());
    assert_eq!(call(&mut i, "caught").unwrap(), "EvalError".into());
    // The setting is the image's: a reset and new limits keep it.
    i.reset().unwrap();
    i.set_limits(Limits::default());
    assert!(matches!(call(&mut i, "viaEval"), Err(Error::Exception(_))));
    // Setup sources are covered too, scripts and modules.
    for source in [
        Source::script("t.js", "eval('1')"),
        Source::module("m.js", "export const f = new Function('return 1');"),
    ] {
        let e = Image::builder()
            .dynamic_code(false)
            .source(source)
            .build()
            .unwrap_err();
        match e {
            Error::Exception(e) => assert!(e.message.starts_with("EvalError: "), "{}", e.message),
            other => panic!("{other:?}"),
        }
    }
}
