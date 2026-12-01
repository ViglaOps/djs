//! The embedding API (ARCH "Execution API").
//!
//! ```text
//! Vm::new(opts)                      a fresh VM: heap, realm, interpreter state
//! vm.instantiate(template)           a closure for a compiled top-level template
//! vm.call(f, this, args)             pushes the entry frame; does not run it
//! vm.run(fuel) -> Status             Done | Threw | OutOfFuel | HostCall | Idle
//!                                    (the job queue runs after the entry call, D1370)
//! vm.host_call(id)                   the fn id, `this` and arguments of a parked call
//! vm.resolve_host_call(id, result)   completes it; then `run` again
//! vm.bytes() / Vm::from_bytes(..)    the whole VM as a position-independent image
//! ```
//!
//! Values returned by the API (`Status::Done(v)`, `host_call` arguments) are raw heap
//! references: valid until the next `run` or collection. Keep them in a
//! [`Handle`](crate::heap::Handle) to hold them longer.

mod call_site;
mod format;
mod image;
mod module;
pub mod registry;
#[cfg(feature = "snapshot")]
pub mod snapshot;

use alloc::string::String;
use alloc::vec::Vec;

use crate::heap::cells::{HostCall, Interp, ValueArray};
use crate::heap::{
    Heap, HeapError, LoadError, ObjectClass, PropFlags, PropertyDescriptor, Ref, atoms,
};
use crate::interp::realm::{self, Intrinsic, define_hidden, intrinsic_obj};
use crate::interp::run::{self, Exec};
use crate::interp::{Continuation, state};
pub use crate::interp::{ErrorKind, ExecOptions, RunState, Status};
use crate::value::{Obj, Str, Value};
pub use call_site::CallSite;
pub use module::{IMPORT_FN_ID, ModuleKind, ModuleLoader, ModuleReferrer, ModuleSource};

/// `HostCall::FLAGS`: returned by `Vm::new_host_calls` already.
const HOST_CALL_REPORTED: u32 = 1;

/// The generated prelude (`builtins/gen/prelude.js`, D1172); builds without `embed` leave
/// out the builtins tagged `// @embed-only` (D3175).
#[cfg(feature = "embed")]
const PRELUDE: &str = include_str!("../../../../builtins/gen/prelude.js");
#[cfg(not(feature = "embed"))]
const PRELUDE: &str = include_str!("../../../../builtins/gen/prelude-noembed.js");

// `SOURCE_HASH`: the library's non-test sources, djs-libm's and the prelude (build.rs,
// D1330, D3174) and the enabled cargo features (`BUILD_INPUTS`, D1750).
include!(concat!(env!("OUT_DIR"), "/source_hash.rs"));

/// The engine build hash (D1320, D1330): the heap layout (with the well-known atoms),
/// the instruction table, the intrinsic ids and the source hash. It identifies the build
/// (`djs_build_hash`; Sandbox journals replay only on it), and a VM image loads only into
/// the build whose hash it carries (`Roots::BUILD`, D3641).
pub const BUILD_HASH: u32 = {
    use crate::bytecode::intrinsics::INTRINSICS_HASH;
    use crate::bytecode::{OPS_HASH, build_hash};
    build_hash(
        build_hash(
            build_hash(crate::heap::cells::LAYOUT_HASH, OPS_HASH),
            INTRINSICS_HASH,
        ),
        SOURCE_HASH,
    )
};

/// What WeakRef and FinalizationRegistry do (D1680). Collection timing depends on the heap
/// cap and the GC policy, so a host that needs runs to repeat exactly pins them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeakRefs {
    /// Weak, as the spec intends: targets die in collections, and FinalizationRegistry
    /// callbacks run afterwards (D1513).
    #[default]
    Collected,
    /// Strong: `deref` always returns the target and cleanup callbacks never run, whenever
    /// collections run (the spec allows an engine that never collects). Applies to the
    /// WeakRefs and registry cells created afterwards.
    Strong,
}

/// VM configuration.
#[derive(Clone, Copy, Debug)]
pub struct VmOptions {
    /// The heap's memory cap in bytes.
    pub memory_limit: usize,
    pub exec: ExecOptions,
    /// Install the builtins of `builtins/gen/prelude.js` at creation (default). Off gives
    /// a bare realm (interpreter tests, measuring the prelude's cost).
    pub prelude: bool,
    /// The seed of `Math.random` (ARCH "Nondeterminism": the host decides; 0 means the
    /// fixed default). Applied by `Vm::new` and after copying a base (`from_base`); a
    /// restored image (`from_bytes`) continues its own sequence.
    pub random_seed: u64,
    /// WeakRef and FinalizationRegistry (D1680). Applied by `Vm::new` and `from_base`; a
    /// restored image keeps what it had (the mode is heap state).
    pub weak_refs: WeakRefs,
    /// Frozen builtins (D022, D2304): the builtin objects of the base image behave as
    /// frozen (writes refused, descriptors non-writable and non-configurable, not
    /// extensible), and an assignment that meets one of their read-only properties on
    /// another object's prototype chain defines an own property on that object (the
    /// override fix of SES and Node's `--frozen-intrinsics`). The global object stays
    /// ordinary. Applied by `Vm::new` and `from_base`; a restored image keeps its mode.
    pub frozen_builtins: bool,
    /// Arms the prefix write barrier (D2065) without frozen builtins: in debug builds, a
    /// write into the builtin prefix panics. For test suites whose scripts never change
    /// builtins (TESTING.md lists them); frozen builtins arm it anyway. Not part of the
    /// image: applied at creation and restore. Release builds ignore it.
    pub prefix_barrier: bool,
}

impl Default for VmOptions {
    fn default() -> Self {
        VmOptions {
            memory_limit: crate::heap::DEFAULT_LIMIT,
            exec: ExecOptions::default(),
            prelude: true,
            random_seed: crate::builtins::number::DEFAULT_RANDOM_SEED,
            weak_refs: WeakRefs::Collected,
            frozen_builtins: false,
            prefix_barrier: false,
        }
    }
}

/// Misuse of the API.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VmError {
    /// `call` while a call is in progress (running or parked).
    Busy,
    /// `resolve_host_call` with an id the VM is not parked on.
    UnknownHostCall,
    Heap(HeapError),
}

impl From<HeapError> for VmError {
    fn from(e: HeapError) -> Self {
        VmError::Heap(e)
    }
}

/// A pending host call, as the embedder sees it: the call the VM is parked on, or an
/// async call (D1374).
#[derive(Clone, Debug)]
pub struct HostCallInfo {
    pub fn_id: u32,
    pub this: Value,
    pub args: Vec<Value>,
    /// An async host call: the script got a promise and went on.
    pub is_async: bool,
}

/// The collections an embedder can ask for.
#[derive(Clone, Copy)]
enum Collection {
    Full,
    Seal,
    Canonical,
}

/// A VM: a heap with a realm and interpreter state. Everything is in the heap; the
/// struct only holds options.
pub struct Vm {
    heap: Heap,
    opts: VmOptions,
}

impl Vm {
    pub fn new(opts: VmOptions) -> Result<Vm, HeapError> {
        let mut heap = Heap::with_limit(opts.memory_limit)?;
        heap.arena_mut()
            .set(0, crate::heap::cells::Roots::BUILD, BUILD_HASH);
        state::init(&mut heap)?;
        realm::init(&mut heap)?;
        let mut vm = Vm { heap, opts };
        crate::builtins::number::set_seed(&mut vm.heap, opts.random_seed);
        if opts.prelude {
            #[cfg(djs_prelude)]
            vm.install_prelude()?;
            // A wasm build without the `prelude` feature starts VMs from the base image
            // (D3094).
            #[cfg(not(djs_prelude))]
            panic!(
                "this build cannot run the prelude: Vm::new needs djs-core's `prelude` feature in wasm"
            );
        }
        vm.set_weak_refs(opts.weak_refs);
        if opts.frozen_builtins {
            // Without a base image, the realm is made into one: the builtin prefix with
            // the per-VM cells above it (D2063).
            if vm.heap.base_end() == 0 {
                vm.prepare_base_image()?;
            }
            vm.heap.set_frozen_builtins(true);
        }
        vm.heap.force_prefix_barrier(opts.prefix_barrier);
        Ok(vm)
    }

    /// Compiles the generated prelude in privileged mode and runs it (D1172, D1281): it
    /// installs the builtin methods and registers the `@intrinsic` builtins. Compiled at
    /// every VM creation until there is a base image (ARCH G2).
    #[cfg(djs_prelude)]
    fn install_prelude(&mut self) -> Result<(), HeapError> {
        use crate::compiler::{CompileErrorKind, CompileOptions};
        let opts = CompileOptions::privileged_script("<prelude>");
        let template = match crate::compiler::compile(&mut self.heap, PRELUDE.as_bytes(), &opts) {
            Ok(t) => t,
            Err(e) if e.kind == CompileErrorKind::OutOfMemory => {
                return Err(HeapError::OutOfMemory);
            }
            Err(e) if e.kind == CompileErrorKind::HostOutOfMemory => {
                return Err(HeapError::HostOutOfMemory);
            }
            Err(e) => panic!("the prelude does not compile: {e}"),
        };
        // Privileged templates carry no script (D1980); traces know them by their flag.
        if let Some(script) = crate::bytecode::template::debug_info(&self.heap, template.0)
            .script
            .get()
        {
            let r = realm::realm(&self.heap);
            self.heap.arena_mut().write(
                crate::heap::cells::Realm::INTRINSICS.at(r, Intrinsic::PreludeScript as u32),
                Value::internal(script),
            );
        }
        let f = self.instantiate(template)?;
        let this = Value::object(self.global());
        self.call(f, this, &[])
            .map_err(|_| HeapError::OutOfMemory)?;
        match self.run(u64::MAX) {
            Status::Done(_) => {}
            Status::Threw(e)
                if e == crate::interp::intrinsic(&self.heap, Intrinsic::OutOfMemoryError) =>
            {
                return Err(HeapError::OutOfMemory);
            }
            s => {
                let shown = match s {
                    Status::Threw(e) => self.display(e),
                    _ => alloc::format!("{s:?}"),
                };
                panic!("the prelude failed: {shown}");
            }
        }
        state::set_state(&mut self.heap, RunState::Idle);
        // `performance` is frozen (0324): the prelude's installs on it are done.
        if let Some(p) = self.global_path("performance").and_then(|v| v.as_object()) {
            self.freeze(p);
        }
        // The known builtins' names (D3300), now that they exist.
        crate::interp::known::build(&mut self.heap)?;
        Ok(())
    }

    /// Restores a VM from [`Vm::bytes`] of this build (D3641), in any state (including
    /// suspended mid-call or parked on a host call). The whole image is verified: for the
    /// stress modes and tools, which check the heap at every restore.
    pub fn from_bytes(bytes: Vec<u8>, opts: VmOptions) -> Result<Vm, LoadError> {
        Vm::check_image(&bytes)?;
        Vm::over(Heap::from_bytes(bytes, opts.memory_limit)?, opts)
    }

    /// [`Vm::from_bytes`] for an image this process made (pi's prelude images, an
    /// embedder's image of its setup): only the header and the build hash are
    /// checked, not every cell. Images are not a persistence format (D2700): nothing
    /// loads one from outside the process, so nothing needs the verification there.
    pub fn from_bytes_trusted(bytes: Vec<u8>, opts: VmOptions) -> Result<Vm, LoadError> {
        Vm::check_image(&bytes)?;
        Vm::over(Heap::from_bytes_trusted(bytes, opts.memory_limit)?, opts)
    }

    /// Replaces this VM's state by an image this process made, as
    /// [`Vm::from_bytes_trusted`] would restore it, but keeps the VM's options; the image
    /// is borrowed and copied into this VM's own arena buffer: one copy and, once the
    /// buffer is big enough, no allocation (D3182). For an embedder that resets a VM to
    /// the same image after every call (djs-embed). On an error the VM has no heap left
    /// and must be dropped.
    #[cfg(feature = "embed")]
    pub fn reset_to(&mut self, image: &[u8]) -> Result<(), LoadError> {
        Vm::check_image(image)?;
        let mut bytes = self.heap.arena_mut().take_bytes();
        bytes.clear();
        bytes
            .try_reserve_exact(image.len())
            .map_err(|_| LoadError::TooLarge)?;
        bytes.extend_from_slice(image);
        let mut fresh = Vm::over(
            Heap::from_bytes_trusted(bytes, self.opts.memory_limit)?,
            self.opts,
        )?;
        // What the heap derived for itself and keeps for the VM's lifetime.
        #[cfg(feature = "unicode-normalization")]
        {
            fresh.heap.compositions = core::mem::take(&mut self.heap.compositions);
        }
        #[cfg(not(import_interrupt))]
        {
            fresh.heap.interrupt = self.heap.interrupt.take();
        }
        core::mem::swap(&mut self.heap, &mut fresh.heap);
        Ok(())
    }

    /// A new VM from a base image: the image of an idle VM with its prelude installed,
    /// made at build time (`djs-prelude`, D1321). Creating a VM is then a copy, with no
    /// compile. The image is trusted (its cells are not verified: it was verified when it
    /// was built), but its header and build hash are checked.
    ///
    /// What the base holds: the realm (global object, intrinsics, builtins), the atoms
    /// and the compiled prelude. Nothing per VM: no handles, no host functions, no
    /// pending calls. Per-VM state is set up after the copy (see `after_copy`).
    pub fn from_base(base: &[u8], opts: VmOptions) -> Result<Vm, LoadError> {
        Vm::check_image(base)?;
        // Copied into a buffer with the arena's capacity, so the heap does not reallocate
        // it right away (D1942).
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(Heap::image_capacity(base.len(), opts.memory_limit))
            .map_err(|_| LoadError::TooLarge)?;
        bytes.extend_from_slice(base);
        Vm::from_base_vec(bytes, opts)
    }

    /// [`Vm::from_base`] on a buffer the caller owns, which becomes the arena: no copy
    /// (D2060). A wasm instance decodes or receives the base straight into it.
    pub fn from_base_vec(mut bytes: Vec<u8>, opts: VmOptions) -> Result<Vm, LoadError> {
        Vm::check_image(&bytes)?;
        let cap = Heap::image_capacity(bytes.len(), opts.memory_limit);
        bytes
            .try_reserve_exact(cap.saturating_sub(bytes.len()))
            .map_err(|_| LoadError::TooLarge)?;
        let heap = Heap::from_bytes_trusted(bytes, opts.memory_limit)?;
        let mut vm = Vm::over(heap, opts)?;
        if vm.state() != RunState::Idle || vm.heap.handle_count() != 0 {
            return Err(LoadError::BadHeader);
        }
        vm.after_copy().map_err(|_| LoadError::TooLarge)?;
        Ok(vm)
    }

    /// Per-VM initialization after copying a base: state that must not be shared between
    /// VMs or baked into the base: the `Math.random` seed and the weak-reference mode.
    fn after_copy(&mut self) -> Result<(), HeapError> {
        let seed = self.opts.random_seed;
        crate::builtins::number::set_seed(&mut self.heap, seed);
        self.set_weak_refs(self.opts.weak_refs);
        self.heap.set_frozen_builtins(self.opts.frozen_builtins);
        self.heap.force_prefix_barrier(self.opts.prefix_barrier);
        Ok(())
    }

    /// Whether the builtins are frozen ([`VmOptions::frozen_builtins`], D2304).
    pub fn frozen_builtins(&self) -> bool {
        self.heap.frozen_builtins()
    }

    /// Sets what WeakRef and FinalizationRegistry do (D1680); set it before running code.
    /// It applies to the weak references created afterwards.
    pub fn set_weak_refs(&mut self, mode: WeakRefs) {
        self.heap.set_weak_refs_strong(mode == WeakRefs::Strong);
    }

    /// The build hash (D3641), before anything else: an image of another build must be
    /// rejected as that, not fail verification somewhere in the middle.
    fn check_image(bytes: &[u8]) -> Result<(), LoadError> {
        let u32_at = |f: crate::heap::layout::Field<u32>| {
            let at = f.offset as usize;
            bytes
                .get(at..at + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        use crate::heap::cells::{self, Roots};
        if bytes.first() != Some(&(crate::heap::CellKind::Roots as u8))
            || u32_at(Roots::MAGIC) != Some(cells::MAGIC)
            || u32_at(Roots::VERSION) != Some(cells::LAYOUT_HASH)
        {
            return Err(LoadError::BadHeader);
        }
        match u32_at(Roots::BUILD) {
            Some(BUILD_HASH) => Ok(()),
            Some(found) => Err(LoadError::OtherBuild(found)),
            None => Err(LoadError::BadHeader),
        }
    }

    fn over(mut heap: Heap, opts: VmOptions) -> Result<Vm, LoadError> {
        if state::interp(&heap) == 0 || heap.realm().as_internal().is_none() {
            return Err(LoadError::BadHeader);
        }
        heap.force_prefix_barrier(opts.prefix_barrier);
        Ok(Vm { heap, opts })
    }

    /// The arena as it is: the complete VM state, including dead value-stack slots above
    /// the stack pointer that the next instructions overwrite. For images use
    /// [`Vm::image`].
    pub fn bytes(&self) -> &[u8] {
        self.heap.bytes()
    }

    /// The VM image (D2308): [`Vm::bytes`] with the value-stack slots above the stack
    /// pointer cleared, so that an image holds nothing a run left behind there and equal
    /// states give equal images however they were sliced. The slots are dead: the
    /// interpreter writes before it reads them, and every collection clears them before it
    /// traces the stack, so clearing them here changes nothing the VM does afterwards.
    pub fn image(&mut self) -> &[u8] {
        tidy_stack(&mut self.heap, false);
        self.heap.bytes()
    }

    pub fn heap(&self) -> &Heap {
        &self.heap
    }

    pub fn heap_mut(&mut self) -> &mut Heap {
        &mut self.heap
    }

    pub fn options(&self) -> VmOptions {
        self.opts
    }

    pub fn set_options(&mut self, opts: VmOptions) {
        self.opts = opts;
    }

    pub fn state(&self) -> RunState {
        state::state(&self.heap)
    }

    /// The global object.
    pub fn global(&self) -> Obj {
        intrinsic_obj(&self.heap, Intrinsic::Global)
    }

    /// The global lexical record: Script-level `let`/`const`/`class` bindings as data
    /// properties of a hidden object (D1220). For tools that read the heap (the REPL's
    /// completion); an uninitialized binding holds `Value::UNINITIALIZED`.
    pub fn global_lexical(&self) -> Obj {
        crate::interp::realm::global_lex(&self.heap)
    }

    /// A closure for a top-level `FuncTemplate` (one without captures).
    pub fn instantiate(&mut self, template: Ref) -> Result<Value, HeapError> {
        let proto = intrinsic_obj(&self.heap, Intrinsic::FunctionProto);
        let f = self.heap.alloc_closure(Some(proto), template.0, 0)?;
        Ok(Value::object(f))
    }

    /// Compiles `src` (UTF-8) and returns the top-level function, ready for
    /// [`Vm::call`]. Call it with `this` = the global object; in
    /// [`Goal::AsyncBody`](crate::compiler::Goal) mode, pass the parameters as arguments.
    /// Until async functions exist, an async body runs as a plain function body.
    pub fn compile(
        &mut self,
        src: &[u8],
        opts: &crate::compiler::CompileOptions<'_>,
    ) -> Result<Value, crate::compiler::CompileError> {
        let template = crate::compiler::compile(&mut self.heap, src, opts)?;
        self.instantiate(template)
            .map_err(|e| crate::compiler::CompileError {
                kind: if e == HeapError::HostOutOfMemory {
                    crate::compiler::CompileErrorKind::HostOutOfMemory
                } else {
                    crate::compiler::CompileErrorKind::OutOfMemory
                },
                message: String::from(e.as_str()),
                pos: 0,
                line: 0,
                col: 0,
            })
    }

    /// A function implemented by the embedder: calling it parks the VM with
    /// `Status::HostCall { fn_id, .. }`.
    pub fn new_host_function(&mut self, fn_id: u32, name: &str) -> Result<Value, HeapError> {
        let proto = intrinsic_obj(&self.heap, Intrinsic::FunctionProto);
        let f = self
            .heap
            .alloc_object(ObjectClass::HostFunction, Some(proto), 1)?;
        self.heap.set_object_slot(f, 0, Value::int(fn_id as i32));
        let n = self.heap.alloc_str(name)?;
        let d = PropertyDescriptor::data(Value::string(n), PropFlags::CONFIGURABLE);
        self.heap.define_own_property(f, atoms::NAME, &d)?;
        Ok(Value::object(f))
    }

    /// An async host function (D1374): calling it returns a promise at once and adds a
    /// pending call (see [`Vm::new_host_calls`]); the VM goes on running. Resolving the
    /// call with [`Vm::resolve_host_call`] settles the promise.
    pub fn new_async_host_function(&mut self, fn_id: u32, name: &str) -> Result<Value, HeapError> {
        let f = self.new_host_function(fn_id, name)?;
        let o = f.as_object().expect("a function object");
        let flags = self.heap.cell_flags(o.offset());
        self.heap.set_cell_flags(
            o.offset(),
            flags | crate::heap::cells::flags::OBJ_HOST_ASYNC,
        );
        Ok(f)
    }

    /// The async host calls made since the last `new_host_calls`, oldest first. Read
    /// them whenever `run` returns, with [`Vm::host_call`], and start them.
    pub fn new_host_calls(&mut self) -> Vec<u32> {
        let calls = self.async_calls();
        let mut out = Vec::new();
        for c in calls {
            let flags = self.heap.arena().get(c, HostCall::FLAGS);
            if flags & HOST_CALL_REPORTED == 0 {
                self.heap
                    .arena_mut()
                    .set(c, HostCall::FLAGS, flags | HOST_CALL_REPORTED);
                out.push(self.heap.arena().get(c, HostCall::ID));
            }
        }
        out
    }

    /// Every async host call that is not resolved yet, oldest first (after a restore,
    /// the embedder re-issues or replays these).
    pub fn pending_host_calls(&self) -> Vec<u32> {
        self.async_calls()
            .into_iter()
            .map(|c| self.heap.arena().get(c, HostCall::ID))
            .collect()
    }

    /// The `HostCall` cells of the pending async calls.
    fn async_calls(&self) -> Vec<u32> {
        let table = state::host_calls(&self.heap);
        (0..self.heap.value_array_len(table))
            .map(|i| self.heap.value_array_get(table, i).as_internal().unwrap())
            .filter(|&c| {
                self.heap
                    .arena()
                    .get::<Value>(c, HostCall::PROMISE)
                    .as_object()
                    .is_some()
            })
            .collect()
    }

    /// A new ordinary object with a null prototype (a host's namespace object, D3623).
    pub fn new_null_proto_object(&mut self) -> Result<Obj, HeapError> {
        self.heap.new_object(None)
    }

    /// A new ordinary object.
    pub fn new_object(&mut self) -> Result<Obj, HeapError> {
        let proto = intrinsic_obj(&self.heap, Intrinsic::ObjectProto);
        self.heap.new_object(Some(proto))
    }

    /// Defines a property of an object the way builtins are defined (writable,
    /// configurable, not enumerable).
    pub fn define(&mut self, o: Obj, name: &str, v: Value) -> Result<(), HeapError> {
        let key = self.heap.atom_str(name)?;
        define_hidden(&mut self.heap, o, key, v)
    }

    /// Defines a data property with `flags`: enumerable as an assignment makes host data
    /// (a host error's `code` or `structuredOutput`, D3592), or read-only and
    /// non-configurable (the globals a host binds, D3621).
    pub fn define_with(
        &mut self,
        o: Obj,
        name: &str,
        v: Value,
        flags: PropFlags,
    ) -> Result<(), HeapError> {
        let key = self.heap.atom_str(name)?;
        self.heap
            .define_own_property(o, key, &PropertyDescriptor::data(v, flags))?;
        Ok(())
    }

    /// Freezes an ordinary object as `Object.freeze` does (no proxies): the host's
    /// namespace objects once the sandbox made them (0295). False if it cannot be frozen.
    pub fn freeze(&mut self, o: Obj) -> bool {
        matches!(
            crate::builtins::object::set_integrity_level(&mut self.heap, o, true),
            Ok(true)
        )
    }

    /// Defines a global binding (a property of the global object).
    pub fn define_global(&mut self, name: &str, v: Value) -> Result<(), HeapError> {
        let g = self.global();
        self.define(g, name, v)
    }

    /// The value at the dotted `path` from the global object (`tools.read`): own data
    /// properties only, no getters or Proxy traps run. For hosts that bind their values
    /// as globals and find them again by name (D2971); `None` if a step is missing.
    pub fn global_path(&mut self, path: &str) -> Option<Value> {
        let mut v = Value::object(self.global());
        for part in path.split('.') {
            let o = v.as_object()?;
            let k = self.heap.atom_str(part).ok()?;
            v = self.heap.get_own_property(o, k)?.value()?;
        }
        Some(v)
    }

    /// Sets the clock that `Date.now()`, `new Date()` and `performance.now()` read, in ms
    /// since the epoch (ARCH "Nondeterminism", D1383). The VM never reads a system clock:
    /// the host sets it, typically before each run slice. It is heap data, so restores and
    /// replays see the value the host set. Until then it is 0. A fraction of a ms is kept
    /// for `performance.now()`; `Date` truncates it.
    pub fn set_now(&mut self, ms: f64) {
        let v = Value::number(ms);
        crate::interp::realm::set_intrinsic(&mut self.heap, crate::interp::Intrinsic::Clock, v);
    }

    /// Sets the time origin of `performance` (0324): `performance.timeOrigin` is `ms`, and
    /// `performance.now()` is the clock ([`Vm::set_now`]) minus `ms`. A host sets it to the
    /// clock when a run begins. Heap data like the clock, so a snapshot's run keeps its
    /// origin. Until then it is 0.
    pub fn set_time_origin(&mut self, ms: f64) {
        let v = Value::number(ms);
        crate::interp::realm::set_intrinsic(
            &mut self.heap,
            crate::interp::Intrinsic::TimeOrigin,
            v,
        );
    }

    /// Sets the local time zone as a fixed offset in minutes east of UTC (D1383): local
    /// Date methods and toString use it. Default 0 (UTC). There is no daylight saving
    /// rule; a host that cares updates it.
    pub fn set_time_zone_offset(&mut self, minutes: i32) {
        let v = Value::int(minutes);
        crate::interp::realm::set_intrinsic(
            &mut self.heap,
            crate::interp::Intrinsic::TimeZoneOffset,
            v,
        );
    }

    /// Reseeds `Math.random` (see `VmOptions::random_seed`). The state lives in the
    /// heap, so a snapshot continues the same sequence. The key of the VM's string hash
    /// follows the seed (D2433): changing it rehashes the VM's own atoms and Map/Set
    /// tables, which costs time and the size of an image compressed against a reference
    /// image.
    pub fn set_random_seed(&mut self, seed: u64) {
        crate::builtins::number::set_seed(&mut self.heap, seed);
    }

    pub fn new_error(&mut self, kind: ErrorKind, message: &str) -> Result<Value, HeapError> {
        realm::new_error(&mut self.heap, kind, message)
    }

    /// A flat string of `len` zero units for the embedder to fill in place (0162, D2551,
    /// D3770): its code units are at arena offset [`Heap::str_data_offset`], one Latin-1
    /// unit per byte, or UTF-16LE pairs when `two_byte` (then it must end up holding a unit
    /// above 0xFF), and the embedder fills them before anything else allocates (which may
    /// move the arena). Saves a large host string the staging copy and the transcode.
    pub fn reserve_string(&mut self, len: u32, two_byte: bool) -> Result<Str, HeapError> {
        self.heap.alloc_str_uninit(len, two_byte)
    }

    /// Decodes a wire buffer (docs/wire.md) into a value of this VM's realm: objects and
    /// arrays get its prototypes. Allocates but never collects, so the value stays valid
    /// until the next `run` or collection. (Only with `embed`: the wasm modules decode with
    /// `wire::decode`, and even an unused caller moves that function in their code, D3180.)
    #[cfg(feature = "embed")]
    pub fn decode_wire(&mut self, bytes: &[u8]) -> Result<Value, crate::wire::WireError> {
        let opts = crate::wire::DecodeOptions {
            object_proto: Some(intrinsic_obj(&self.heap, Intrinsic::ObjectProto)),
            array_proto: Some(intrinsic_obj(&self.heap, Intrinsic::ArrayProto)),
            ..Default::default()
        };
        crate::wire::decode(&mut self.heap, bytes, &opts)
    }

    /// Encodes plain data as a wire buffer of at most `max_bytes` (`wire::encode`): reads
    /// the heap, never runs JS.
    #[cfg(feature = "embed")]
    pub fn encode_wire(
        &self,
        v: Value,
        max_bytes: usize,
    ) -> Result<Vec<u8>, crate::wire::EncodeError> {
        crate::wire::encode(&self.heap, v, max_bytes)
    }

    /// Starts a call of `f`: pushes the entry frame (or parks on a host function). `run`
    /// executes it. Never collects, so `f`, `this` and the arguments the embedder holds
    /// stay valid until the next `run`.
    pub fn call(&mut self, f: Value, this: Value, args: &[Value]) -> Result<(), VmError> {
        match self.state() {
            RunState::Running | RunState::HostCall | RunState::ThrowPending => {
                return Err(VmError::Busy);
            }
            RunState::Idle | RunState::Done | RunState::Threw => {}
        }
        let i = state::interp(&self.heap);
        for f in [Interp::BP, Interp::HP, Interp::SP, Interp::PC] {
            self.heap.arena_mut().set(i, f, 0);
        }
        // A new call starts without the previous one's overshoot (D1740).
        state::set_fuel_debt(&mut self.heap, 0, 0);
        let argc = u32::try_from(args.len()).map_err(|_| HeapError::OutOfMemory)?;
        state::set_state(&mut self.heap, RunState::Running);
        let mut ex = Exec::new(&mut self.heap, self.opts.exec);
        let r = ex.ensure(2 + argc).and_then(|()| {
            ex.push(f);
            ex.push(this);
            for &a in args {
                ex.push(a);
            }
            ex.call(0, argc, Continuation::Entry, 0)
        });
        match r {
            Ok(_) => ex.flush(),
            Err(fault) => {
                let exc = ex.fault_value(fault, None);
                ex.set_sp(0);
                ex.flush();
                state::set_outcome(&mut self.heap, RunState::Threw, exc);
            }
        }
        Ok(())
    }

    /// Abandons the current call, if any (running, out of fuel, or parked on a host
    /// call): its frames, pending host calls, queued jobs and tracked rejections are
    /// dropped (and delivered results not applied yet) and the VM is `Idle` again,
    /// with its realm and globals intact. For hosts that stop a run that used up its fuel
    /// budget.
    ///
    /// What it guarantees: afterwards the VM is idle and the next [`Vm::call`] starts
    /// cleanly; nothing of the abandoned call runs any more (no frame, no `finally`, no job,
    /// no promise reaction, no host result is applied later); its fuel debt is cleared and
    /// [`Vm::outcome`] is `None`. What it keeps: the heap as the call left it (globals and
    /// objects it changed stay changed, handles stay valid), the clock and the random state.
    /// The abandoned frames' values become garbage for the next collection.
    pub fn abort(&mut self) {
        let i = state::interp(&self.heap);
        let stack = state::stack(&self.heap);
        let sp = self.heap.arena().get(i, Interp::SP);
        // Popped frames must not keep garbage alive.
        for k in 0..sp.min(self.heap.value_array_capacity(stack)) {
            self.heap.value_array_set(stack, k, Value::UNDEFINED);
        }
        let a = self.heap.arena_mut();
        for f in [
            Interp::BP,
            Interp::HP,
            Interp::SP,
            Interp::PC,
            Interp::HOST_CALL,
            Interp::FLAGS,
        ] {
            a.set(i, f, 0);
        }
        let calls = state::host_calls(&self.heap);
        let n = self.heap.value_array_len(calls);
        for k in 0..n {
            self.heap.value_array_set(calls, k, Value::ZERO);
        }
        self.heap.arena_mut().set(calls, ValueArray::LEN, 0);
        run::promise::clear_jobs(&mut self.heap);
        run::promise::clear_inbox(&mut self.heap);
        run::promise::clear_rejections(&mut self.heap);
        state::set_pending_throw(&mut self.heap, Value::UNDEFINED);
        state::set_fuel_debt(&mut self.heap, 0, 0);
        state::set_outcome(&mut self.heap, RunState::Idle, Value::UNDEFINED);
        self.heap.stack_deep = false;
    }

    /// The elastic stack (D3280), for hosts whose stack is small (djs-wasm): with `on`, a
    /// compile that nests deeper than the small stack allows (the parser's and the regexp
    /// parser's limits) does not run again at once on the same stack. [`Vm::compile`]
    /// fails with [`CompileErrorKind::NeedStack`](crate::compiler::CompileErrorKind), a run
    /// whose instruction compiles (indirect `eval`, `Function`, `new RegExp`, a lazy
    /// function's first call) stops before it with [`Status::OutOfFuel`] and
    /// [`Vm::needs_stack`]. The host moves its stack to a larger one and calls again;
    /// that compile then has the full limits. What compiles, the errors, heap images and
    /// fuel are the same either way.
    pub fn set_elastic_stack(&mut self, on: bool) {
        self.heap.stack_elastic = on;
    }

    /// Whether the next compile needs the larger stack ([`Vm::set_elastic_stack`]): after
    /// a compile or run that stopped for it, until that compile ran.
    pub fn needs_stack(&self) -> bool {
        self.heap.stack_deep
    }

    /// The families of Unicode tables (`unicode::PROPS`, `unicode::NORM`) a compile or run
    /// stopped for, as bits (D3350). A build without them built in (`cold-unicode`, the
    /// shipped wasm module) whose host hands them over ([`Vm::set_elastic_stack`]) stops
    /// before any effect, as for the stack: a compile whose source may have a property
    /// escape, an instruction whose regular expression has one, and `normalize` or
    /// `localeCompare` of a string that needs the normalization tables. The host passes
    /// them to [`Vm::set_tables`] and calls again.
    pub fn needs_tables(&self) -> u8 {
        self.heap.tables_need
    }

    /// Hands over the tables of `family` (`unicode::PROPS` or `unicode::NORM`, D3350;
    /// `unicode::tables_valid` checks a copy).
    #[cfg_attr(
        not(any(feature = "regexp-unicode-props", feature = "unicode-normalization")),
        allow(unreachable_code, unused_variables)
    )]
    pub fn set_tables(&mut self, family: u8, bytes: &'static [u8]) {
        match family {
            #[cfg(feature = "regexp-unicode-props")]
            crate::unicode::PROPS => self.heap.props = Some(bytes),
            #[cfg(feature = "unicode-normalization")]
            crate::unicode::NORM => self.heap.norm = Some(bytes),
            _ => return,
        }
        self.heap.tables_need &= !family;
    }

    /// Drops the tables (tests: a build without them built in).
    #[cfg(test)]
    pub(crate) fn drop_tables(&mut self) {
        #[cfg(feature = "regexp-unicode-props")]
        {
            self.heap.props = None;
        }
        #[cfg(feature = "unicode-normalization")]
        {
            self.heap.norm = None;
        }
    }

    /// Runs with `fuel` (instruction cost units).
    pub fn run(&mut self, fuel: u64) -> Status {
        self.run_metered(fuel, u64::MAX).0
    }

    /// A run that ran out of host memory, or ended at its budget inside a leaf call,
    /// abandons the call (D1690, 0319).
    fn after_run(&mut self, st: Status, abandon: bool) -> Status {
        // Debug builds with the barrier armed: the hot loop writes through a raw slice.
        self.heap.check_prefix();
        if st == Status::HostOutOfMemory || abandon {
            self.abort();
        }
        st
    }

    /// [`Vm::run`], also returning the fuel used, for a run whose fuel budget has `left`
    /// fuel in all, this slice's included (`u64::MAX`: no budget; the host's budget, such
    /// as a maximum per call, 0319). Instructions stop at the end of `fuel` and may
    /// overshoot it by the cost of the last one, which the next run pays (D1740); a leaf
    /// call (a sort, a split, `JSON.parse`) stops where its work would pass `left`: then
    /// the status is `OutOfFuel`, the fuel used is `left`, and the call is abandoned (the
    /// VM is idle; what the leaf changed so far stays, a partly sorted array). The fuel
    /// used can exceed `fuel` by the cost of the instruction that ran out (for debuggers
    /// and fuel accounting, 0064).
    pub fn run_metered(&mut self, fuel: u64, left: u64) -> (Status, u64) {
        let mut ex = Exec::new(&mut self.heap, self.opts.exec);
        let st = ex.run(fuel, left);
        let used = ex.fuel_used();
        self.heap.ended = ex.ended();
        let abandon = self.heap.ended != 0;
        (self.after_run(st, abandon), used)
    }

    /// Whether the last run ended at its fuel budget inside a leaf call
    /// ([`Vm::run_metered`]'s `left`): its status was `OutOfFuel`, all of `left` is used,
    /// and the call is abandoned.
    pub fn ended_at_budget(&self) -> bool {
        self.heap.ended == run::END_BUDGET
    }

    /// Sets the host's interrupt poll (0320): asked about every 64K units of a run's
    /// fuel and of a builtin's work, and before a collection. When it says stop, the run
    /// ends at once (status `OutOfFuel`, [`Vm::interrupted`]), inside a builtin too, and
    /// the call is abandoned: the VM is idle and usable. Where it stops is not
    /// deterministic. The poll should stay true until the host has seen the run end. (A
    /// plain function: it reads the host's own flag, a static or a thread's; wasm size.)
    #[cfg(not(import_interrupt))]
    pub fn set_interrupt(&mut self, poll: Option<fn() -> bool>) {
        self.heap.interrupt = poll;
    }

    /// Whether the last run ended because the host's interrupt poll said stop.
    pub fn interrupted(&self) -> bool {
        self.heap.ended == run::END_INTERRUPT
    }

    /// The stack trace of the current call while it is suspended (out of fuel or parked
    /// on a host call), in the format of `Error.prototype.stack`; empty without frames.
    /// For debuggers (0064).
    pub fn backtrace(&mut self) -> String {
        let ex = Exec::new(&mut self.heap, self.opts.exec);
        // Not the program's Error.stackTraceLimit: a debugger's view.
        ex.stack_trace(ex.pc(), run::STACK_TRACE_LIMIT)
    }

    /// The pending host call `call_id` (parked or async).
    pub fn host_call(&self, call_id: u32) -> Option<HostCallInfo> {
        let c = run::host_call_cell(&self.heap, call_id)?;
        let a = self.heap.arena();
        let args: Ref = a.get(c, HostCall::ARGS);
        let n = a.get(args.0, ValueArray::LEN);
        Some(HostCallInfo {
            fn_id: a.get(c, HostCall::FN),
            this: a.get(c, HostCall::THIS),
            args: (0..n)
                .map(|i| self.heap.value_array_get(args.0, i))
                .collect(),
            is_async: a.get::<Value>(c, HostCall::PROMISE).as_object().is_some(),
        })
    }

    /// Completes the host call `call_id` with a value (`Ok`) or an exception (`Err`).
    /// The call the VM is parked on returns or throws at the call; `run` continues
    /// afterwards. An async call (D1374) goes into the host inbox (D1670), in any VM
    /// state: `run` applies it as a macrotask of its own once the job queue is empty
    /// (oldest result first, the job queue drained after each), so the script sees the
    /// same thing whenever the embedder delivers it. Its value is adopted like a resolve
    /// function's argument (thenables too); an exception rejects.
    pub fn resolve_host_call(
        &mut self,
        call_id: u32,
        result: Result<Value, Value>,
    ) -> Result<(), VmError> {
        self.complete_host_call(call_id, result, None)
    }

    /// [`Vm::resolve_host_call`] with the clock `Date.now()` reads from when the result is
    /// applied (ms since the epoch, as [`Vm::set_now`]): for an async call, when `run`
    /// takes it from the inbox; for the parked call, now. Lets a host give every result
    /// its own virtual time (a replay) without running the VM between results.
    pub fn resolve_host_call_at(
        &mut self,
        call_id: u32,
        result: Result<Value, Value>,
        now_ms: f64,
    ) -> Result<(), VmError> {
        self.complete_host_call(call_id, result, Some(now_ms))
    }

    fn complete_host_call(
        &mut self,
        call_id: u32,
        result: Result<Value, Value>,
        now: Option<f64>,
    ) -> Result<(), VmError> {
        if let Some(c) = run::host_call_cell(&self.heap, call_id) {
            let p: Value = self.heap.arena().get(c, HostCall::PROMISE);
            if let Some(p) = p.as_object() {
                run::promise::inbox_push(&mut self.heap, p, result, now)?;
                run::remove_host_call(&mut self.heap, call_id);
                return Ok(());
            }
        }
        let i = state::interp(&self.heap);
        if self.state() != RunState::HostCall
            || self.heap.arena().get(i, Interp::HOST_CALL) != call_id
        {
            return Err(VmError::UnknownHostCall);
        }
        if let Some(ms) = now {
            self.set_now(ms);
        }
        let (cont, entry) = run::parked(&self.heap);
        run::remove_host_call(&mut self.heap, call_id);
        self.heap.arena_mut().set(i, Interp::HOST_CALL, 0);
        if entry {
            let (s, v) = match result {
                Ok(v) => (RunState::Done, v),
                Err(e) => (RunState::Threw, e),
            };
            state::set_outcome(&mut self.heap, s, v);
            return Ok(());
        }
        match result {
            Ok(v) => {
                let mut ex = Exec::new(&mut self.heap, self.opts.exec);
                match cont {
                    Continuation::PushResult => ex.push(v),
                    Continuation::Replace(slot) | Continuation::Retry(slot) => ex.set_slot(slot, v),
                    _ => {}
                }
                ex.flush();
                state::set_state(&mut self.heap, RunState::Running);
            }
            Err(e) => {
                state::set_pending_throw(&mut self.heap, e);
                state::set_state(&mut self.heap, RunState::ThrowPending);
            }
        }
        Ok(())
    }

    /// How the entry call ended, while no frame is active: its return value (`Ok`) or
    /// exception (`Err`). `run` hands it out with `Done`/`Threw`, but also returns `Idle`
    /// after the call returned while async host calls are pending; the next `call`
    /// replaces it (0174: a REPL input's promise).
    pub fn outcome(&self) -> Option<Result<Value, Value>> {
        let v = state::result(&self.heap);
        match self.state() {
            RunState::Done => Some(Ok(v)),
            RunState::Threw => Some(Err(v)),
            _ => None,
        }
    }

    /// The state of a Promise: `None` if `v` is not a promise, `Some(None)` while it is
    /// pending, else its result (`Ok` fulfilled, `Err` rejected). For hosts whose entry
    /// function returns a promise (an async body).
    #[allow(clippy::option_option)]
    pub fn promise_state(&self, v: Value) -> Option<Option<Result<Value, Value>>> {
        use run::promise;
        let p = promise::as_promise(&self.heap, v)?;
        let r = promise::result_of(&self.heap, p);
        Some(match promise::state_of(&self.heap, p) {
            promise::FULFILLED => Some(Ok(r)),
            promise::REJECTED => Some(Err(r)),
            _ => None,
        })
    }

    /// Marks a promise handled (as a `then` would, D1423): its rejection is not reported
    /// by `take_unhandled_rejections`. For an embedder that consumes the outcome itself,
    /// such as an async body's result promise. No-op for other values.
    pub fn mark_promise_handled(&mut self, v: Value) {
        if let Some(p) = run::promise::as_promise(&self.heap, v) {
            run::promise::mark_handled(&mut self.heap, p);
        }
    }

    /// The reasons of the promises that were rejected without a handler and still have
    /// none (HostPromiseRejectionTracker, D1373), oldest first; they are forgotten. Check
    /// after `run` returns `Done`, `Threw` or `Idle` (the job queue is empty then), the way
    /// qjs reports `Possibly unhandled promise rejection`.
    pub fn take_unhandled_rejections(&mut self) -> Vec<Value> {
        run::promise::take_rejections(&mut self.heap)
            .into_iter()
            .map(|p| run::promise::result_of(&self.heap, p))
            .collect()
    }

    /// Formats a value the way `console.log` shows it in `djs run`: strings raw, Errors
    /// as `Name: message`, everything else as JSON with a `String()`-like fallback.
    pub fn display(&mut self, v: Value) -> String {
        format::display(&mut self.heap, v)
    }

    /// The `stack` of an Error object, if it has one: an own data property `stack` (a
    /// script assigned one) or else the trace it recorded (D1971). Never runs JS.
    pub fn error_stack(&self, v: Value) -> Option<String> {
        let o = v.as_object()?;
        let s = match self.heap.get_own_property(o, atoms::STACK) {
            Some(p) => p.value()?.as_string()?,
            None => crate::interp::realm::error_stack_slot(&self.heap, v).as_string()?,
        };
        Some(self.heap.str_to_string(s))
    }

    /// Collects garbage now (a full collection). Raw values held outside the heap are
    /// invalid afterwards.
    pub fn collect(&mut self) -> Result<(), HeapError> {
        self.collect_as(Collection::Full)
    }

    /// [`Vm::collect`], then everything live is old (`Heap::seal`, D2041): the
    /// collections while scripts run leave it alone. For the end of a native embedder's
    /// setup, whose image it then starts every script from.
    pub fn seal(&mut self) -> Result<(), HeapError> {
        let g = self.global();
        self.heap.move_to_end(g)?;
        self.collect_as(Collection::Seal)
    }

    /// [`Vm::collect`] by copying (Cheney, `Heap::collect_canonical`): the heap comes out
    /// as a function of its object graph alone. For images that should not depend on how
    /// they were built (the base image, 0101).
    ///
    /// The builtin prefix stays as it is (D2064).
    pub fn collect_canonical(&mut self) -> Result<(), HeapError> {
        self.collect_as(Collection::Canonical)
    }

    fn collect_as(&mut self, how: Collection) -> Result<(), HeapError> {
        Self::collect_heap(&mut self.heap, how)?;
        if self.opts.exec.finalization_after_gc {
            self.schedule_finalization_cleanup()?;
        }
        Ok(())
    }

    /// Makes this (idle) VM's heap the base image, as djs-prelude's build does: tables
    /// shrunk to their use (0043), the prelude's internal names dropped (D2253), collected
    /// by copying so that the image depends on its graph alone (0101), then its cells
    /// ordered by kind for the module's gzip (D2251).
    pub fn prepare_base_image(&mut self) -> Result<(), HeapError> {
        // Builtins' `length` and `name` from their templates (D2445), in the prelude's
        // shape tree; the constant pool without the dead installing code's (D2446).
        image::lazy_builtin_props(&mut self.heap)?;
        self.collect()?;
        image::prune_pools(&mut self.heap)?;
        // A VM's own shape tree (D2063), with the shapes of the objects builtins create
        // already in it (D2067): the builtins' shapes keep the prelude's root.
        self.heap
            .arena_mut()
            .set(0, crate::heap::cells::Roots::ROOT_SHAPE, Ref(0));
        for keys in image::BUILTIN_RESULT_SHAPES {
            self.heap.precreate_shapes(keys)?;
        }
        // (Interned before the tables are shrunk: `drop_internal_names` keeps them.)
        for name in image::ENGINE_ATOMS {
            self.heap.atom_str(name)?;
        }
        crate::interp::run::promise::preallocate_queues(&mut self.heap)?;
        let global = self.global().0;
        self.heap.compact_for_image(global)?;
        // Without the prelude's internal names (D2253).
        image::drop_internal_names(&mut self.heap)?;
        // The base's atoms go to the prefix, a VM's own to the tail (D2431).
        self.heap.split_atom_table(image::SESSION_ATOMS)?;
        // The known builtins' values (D3300): what the realm has now is the prefix.
        #[cfg(djs_prelude)]
        crate::interp::known::arm(&mut self.heap)?;
        self.collect_canonical()?;
        let tail = self.prepare_prefix()?;
        let tail_bytes: u32 = tail.iter().map(|&c| self.heap.cell_size(c)).sum();
        self.heap.order_for_image(&tail)?;
        // The image is the builtin prefix of every VM made from it (D022), then the
        // per-VM cells: `BASE_END` is where they start.
        let len = self.heap.arena().len();
        self.heap
            .arena_mut()
            .set(0, crate::heap::cells::Roots::BASE_END, len - tail_bytes);
        // The write gate's boundary (D3290).
        self.heap.refresh_frozen();
        // The prefix's strings cache the fixed hash, not the building VM's keyed one (D2433).
        self.heap.prefix_hashes_to_base();
        // `Heap::set_hash_key` rebuilds Map and Set indexes above the prefix only (D3270).
        let base = self.heap.base_end();
        let prefix_collection = self.heap.cells().take_while(|c| c.offset < base).any(|c| {
            c.kind == crate::heap::CellKind::Object
                && matches!(
                    self.heap.object_class(Obj(c.offset)),
                    ObjectClass::Map
                        | ObjectClass::Set
                        | ObjectClass::WeakMap
                        | ObjectClass::WeakSet
                )
        });
        assert!(!prefix_collection, "a Map or Set in the builtin prefix");
        // The stored threshold by the prefix rule (D2442), now that there is a prefix:
        // a VM's first collection comes after as much growth as later ones.
        self.heap.reset_gc_threshold();
        Ok(())
    }

    /// Readies a collected realm for the builtin prefix (D2063): what a VM would write
    /// lazily into base cells is written now, and the cells a VM writes are listed for
    /// the image's tail (above `BASE_END`), in their order there.
    /// - Every builtin object is marked as a prototype (D1621), so that is not written
    ///   later. (String hashes are not cached in the prefix: `Heap::str_hash`.)
    /// - The root shape is the VM's own (`prepare_base_image` replaced it), and its tree
    ///   goes to the tail: scripts extend it.
    /// - The tail: the realm and its random state, the global object, the global lexical
    ///   record and `Symbol.for`'s registry with their property tables, Map/Set tables,
    ///   the atom table, the host call table, the job queue (allocated now, D2067), the
    ///   interpreter cell, the value stack and the VM's shape tree.
    fn prepare_prefix(&mut self) -> Result<Vec<u32>, HeapError> {
        use crate::heap::cells::{Object, Realm, Roots};
        let cells: Vec<(u32, crate::heap::CellKind)> =
            self.heap.cells().map(|c| (c.offset, c.kind)).collect();
        // The objects the tail takes (below) are a VM's own, not prototypes.
        let realm = realm::realm(&self.heap);
        let lex: Ref = self.heap.arena().get(realm, Realm::GLOBAL_LEX);
        let registry = realm::intrinsic(&self.heap, Intrinsic::SymbolRegistry)
            .as_object()
            .map_or(0, |o| o.0);
        let own = [self.global().0, lex.0, registry];
        for &(c, kind) in &cells {
            match kind {
                // Any builtin can end up on a prototype chain (a class extending one, an
                // object created from one): all are marked now rather than when an
                // inline cache first caches through them.
                crate::heap::CellKind::Object if !own.contains(&c) => {
                    self.heap.mark_proto(Obj(c));
                }
                _ => {}
            }
        }
        let h = &self.heap;
        let a = h.arena();
        let mut tail: Vec<u32> = h
            .first_grown(self.global())
            .into_iter()
            .map(|e| h.first_grown_target(e))
            .filter(|&t| t != 0)
            .collect();
        let internal = |v: Value| v.as_internal().unwrap_or(0);
        let global = self.global().0;
        let mut front = alloc::vec![
            realm,
            internal(realm::intrinsic(h, Intrinsic::RandomState)),
            // The prelude function table: the known builtins' first change shortens it
            // (D3300).
            internal(realm::intrinsic(h, Intrinsic::PreludeFunctions)),
            global,
            lex.0,
            registry,
        ];
        for o in [lex.0, registry] {
            if o != 0 {
                let p: Ref = a.get(o, Object::PROPS);
                front.push(p.0);
            }
        }
        // The atom table's cell goes with its entries and index (last in `tail`).
        let atoms: Ref = a.get(0, Roots::ATOMS);
        let interp: Ref = a.get(0, Roots::INTERP);
        let stack: Ref = a.get(0, Roots::STACK);
        let jobs: Ref = a.get(0, Roots::JOBS);
        let queues = [
            jobs.0,
            a.get::<Ref>(interp.0, crate::heap::cells::Interp::INBOX).0,
            a.get::<Ref>(interp.0, crate::heap::cells::Interp::REJECTIONS)
                .0,
        ];
        let calls: Ref = a.get(0, Roots::HOST_CALLS);
        let at = tail.len().saturating_sub(2);
        tail.insert(at, atoms.0);
        front.append(&mut tail);
        front.extend(h.root_shape_tree());
        front.push(calls.0);
        front.extend_from_slice(&queues);
        front.extend_from_slice(&[interp.0, stack.0]);
        let mut seen = alloc::collections::BTreeSet::new();
        front.retain(|&c| c != 0 && seen.insert(c));
        Ok(front)
    }

    /// A collection of `heap` alone (no finalization scheduling).
    fn collect_heap(heap: &mut Heap, how: Collection) -> Result<(), HeapError> {
        // Popped values above `sp` must not keep garbage alive (as at the interpreter's
        // safepoints): the stack is traced to its full capacity.
        // Not shrunk for a seal: a new stack would land after the cells it moved to the
        // end (D2057).
        tidy_stack(heap, !matches!(how, Collection::Seal));
        match how {
            Collection::Full => heap.collect(),
            Collection::Seal => heap.seal(),
            Collection::Canonical => heap.collect_canonical(),
        }
        .map(|_| ())
    }

    /// A hash of the VM's state that does not depend on when it last collected (D1730):
    /// FNV-1a (64 bits) over the image a collection would leave. Computed on a copy, so
    /// the VM itself is unchanged and a check never perturbs the run it checks. Two VMs
    /// with the same graph (the same script, inputs and engine build) have the same hash,
    /// whatever their fuel slices, snapshots or collection points were (D1090, D1601).
    /// Needs memory for the copy and its collection (about three times the arena).
    pub fn canonical_hash(&self) -> Result<u64, HeapError> {
        let limit = (self.heap.bytes().len()).max(self.opts.memory_limit);
        let mut copy = Heap::from_bytes_trusted(self.heap.bytes().to_vec(), limit)
            .map_err(|_| HeapError::OutOfMemory)?;
        Self::collect_heap(&mut copy, Collection::Canonical)?;
        Ok(fnv64(copy.bytes()))
    }

    /// Queues a cleanup job for every FinalizationRegistry with cells whose targets
    /// died in a collection (HostEnqueueFinalizationRegistryCleanupJob); the number of
    /// jobs. They run at the next `run`. Collections do this themselves unless
    /// `ExecOptions::finalization_after_gc` is off (D1513).
    pub fn schedule_finalization_cleanup(&mut self) -> Result<usize, HeapError> {
        crate::interp::run::late::schedule_finalization_cleanup(&mut self.heap)
    }
}

/// The value stack in an image (D2308): zeroes the slots above the stack pointer, as a
/// fresh stack has them (a zero word is the Number +0, which holds no reference). With
/// `shrink` (before a full collection the embedder asks for), a stack that grew for
/// a deep recursion, whose capacity every later image would carry (32K slots, 256 KB,
/// after 2,000 nested calls), also moves its live slots to a stack of `max(256, 2 * sp)`
/// slots when that is at most half of it; the old one is garbage. Only between runs (no interpreter holds the stack's offset), so it costs a run
/// nothing, and the interpreter grows it again on demand.
#[inline]
fn tidy_stack(heap: &mut Heap, shrink: bool) {
    let sp = heap.arena().get(state::interp(heap), Interp::SP);
    let cap = heap.value_array_capacity(state::stack(heap));
    let keep = crate::heap::IMAGE_STACK.max(2 * sp);
    let cap = if shrink && cap >= 2 * keep { keep } else { cap };
    // A failed allocation keeps the old stack, its dead slots zeroed.
    let _ = state::move_stack(heap, sp, cap);
}

/// FNV-1a, 64 bits.
fn fnv64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(all(test, feature = "embed"))]
mod encoding_tests;
#[cfg(test)]
mod frozen_tests;
#[cfg(all(test, feature = "embed"))]
mod module_tests;
#[cfg(all(
    test,
    feature = "regexp-unicode-props",
    feature = "unicode-normalization",
    not(feature = "cold-unicode")
))]
mod props_tests;
#[cfg(test)]
mod tests;
