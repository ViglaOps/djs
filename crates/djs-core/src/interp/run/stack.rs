//! Stack traces (D1282, D2030, D2050): the frames of the current call, as the default
//! `stack` string in QuickJS's format or, with `Error.prepareStackTrace` set, as the
//! CallSite objects it is called with.
//!
//! The VM cannot call JS while it creates an error, so with a prepare function a new
//! error's stack is first a *pending* record: an internal Record of `[callsites, default
//! string, prepare function, Error constructor]`. The prelude finishes it
//! (`%FinishStack`, builtins/error.ts): the Error constructors and
//! `Error.captureStackTrace` at once, the VM's own errors when they are thrown (the
//! throw calls `%ThrowWithStack`, see `Exec::throw_fault`), and any other error when its
//! `stack` is first read. Rust readers (`Vm::error_stack`, the REPL) see the default
//! string of a pending record.
use crate::PushOut;

use alloc::vec::Vec;

use super::*;
use crate::heap::atoms;
use crate::heap::cells::Script;
use crate::heap::cells::flags::{OBJ_BUILTIN, OBJ_LAZY_NAME};
use crate::value::Str;

/// One frame of a trace. Names and files stay heap strings (no Rust `String` per frame,
/// 0266): the default string is written from them once.
struct TraceFrame {
    /// The function; `None` for the position of a parse error (`<input>`).
    func: Option<Obj>,
    name: Name,
    /// The script's name (`None`: a native frame, or `<input>` without `func`; an
    /// unnamed script's is empty).
    file: Option<Str>,
    /// Line and column.
    pos: Option<(u32, u32)>,
    native: bool,
    construct: bool,
}

/// The name a frame shows.
#[derive(Clone, Copy)]
enum Name {
    /// Anonymous.
    None,
    Str(Str),
    /// A Script's top level or a codemode body.
    Eval,
}

/// The fields of a pending stack record (builtins/error.ts `PendingStack`, D3710).
use crate::builtins::r#gen::records::pending_stack as pending;
const PENDING_SITES: u32 = pending::SITES;
const PENDING_DEFAULT: u32 = pending::DEFAULT_STRING;
const PENDING_PREPARE: u32 = pending::PREPARE;
const PENDING_CTOR: u32 = pending::CTOR;

/// Whether `v` is a pending stack record.
pub(crate) fn is_pending_stack(heap: &Heap, v: Value) -> bool {
    heap.as_record(v, pending::RECORD_KIND).is_some()
}

/// A stack value as Rust readers show it: the default string of a pending record.
pub(crate) fn settled_stack(heap: &Heap, v: Value) -> Value {
    match v.as_object() {
        Some(o) if is_pending_stack(heap, v) => heap.object_slot(o, PENDING_DEFAULT),
        _ => v,
    }
}

impl Exec<'_> {
    /// The frames of a trace, innermost first, at most `limit` (with the `<input>`
    /// position of a parse error first, counting as one).
    /// `skip_prelude`: leave out the prelude frames at the top (the builtin asking).
    /// `below`: leave out every frame up to and including the topmost call of that
    /// function (Error.captureStackTrace's constructorOpt, D2010); no frames if it is not
    /// on the stack.
    fn trace_frames(
        &self,
        pc: u32,
        mut skip_prelude: bool,
        mut below: Option<Obj>,
        limit: u32,
        input: Option<(u32, u32)>,
    ) -> Vec<TraceFrame> {
        let mut out = Vec::new();
        if limit == 0 {
            return out;
        }
        if let Some(pos) = input {
            out.push_out(TraceFrame {
                func: None,
                name: Name::None,
                file: None,
                pos: Some(pos),
                native: false,
                construct: false,
            });
        }
        if !self.has_frame() || out.len() as u32 >= limit {
            return out;
        }
        // A generated builtin that threw (D3260): its frame, as a bytecode one's.
        if let Some(f) = self.native_callee
            && !skip_prelude
            && below.is_none()
        {
            out.push_out(self.native_frame(f));
        }
        let prelude = intrinsic(self.heap, Intrinsic::PreludeScript).as_internal();
        let (mut bp, mut hp, mut pc) = (self.bp, self.hp, pc);
        loop {
            let f = self.get(bp).as_object().expect("frame callee");
            let t = self.heap.closure_template(f);
            let a = self.heap.arena();
            let debug = crate::bytecode::template::debug_info(self.heap, t);
            let script = debug.script;
            let builtin = self.heap.cell_flags(f.offset()) & OBJ_BUILTIN != 0;
            let flags = self.get(hp + frame::FLAGS).as_int().unwrap_or(0);
            // A construct's frame holds its new.target (a call's is undefined).
            let construct = !self.get(hp + frame::NEW_TARGET).is_undefined();
            // Prelude frames: privileged templates (D1980), or the prelude's script.
            let in_prelude =
                u32::from(a.get::<u16>(t, FuncTemplate::FLAGS)) & func_flags::PRIVILEGED != 0
                    || (prelude.is_some() && prelude == script.get());
            skip_prelude &= in_prelude;
            let skipping = below.is_some();
            if below == Some(f) {
                below = None;
            }
            if skip_prelude || skipping {
            } else if builtin {
                // The installed name, not the prelude's internal function name.
                out.push_out(TraceFrame {
                    func: Some(f),
                    name: self.installed_name(f),
                    file: None,
                    pos: None,
                    native: true,
                    construct,
                });
            } else if !in_prelude {
                let kind = func_flags::kind(u32::from(a.get::<u16>(t, FuncTemplate::FLAGS)));
                // A module body has no name (`<anonymous>`, as qjs prints it); a Script's
                // top level and a codemode body are `<eval>`.
                let module = crate::EMBED
                    && kind == func_flags::KIND_SCRIPT
                    && script
                        .get()
                        .is_some_and(|s| a.get::<u32>(s, Script::OPTIONS) & 3 == 3);
                let name = if module {
                    Name::None
                } else if matches!(kind, func_flags::KIND_SCRIPT | func_flags::KIND_ASYNC_BODY) {
                    Name::Eval
                } else if let Some(n) = self.own_name(f) {
                    n
                } else {
                    // (A closure of a template named by an index stores its `name`,
                    // read above; once that is deleted or not a string, the frame is
                    // anonymous, as in qjs.)
                    let name = Atom::from_id(a.get(t, FuncTemplate::NAME));
                    match self.heap.atom_str_value(name) {
                        Some(s) if self.heap.str_len(s) > 0 => Name::Str(s),
                        _ => Name::None,
                    }
                };
                // (An unnamed script's file is empty.)
                let file = match script.get().and_then(|s| a.get(s, Script::NAME).get()) {
                    Some(n) => Some(Str(n)),
                    None => self.heap.atom_str_value(atoms::EMPTY),
                };
                out.push_out(TraceFrame {
                    func: Some(f),
                    name,
                    file,
                    pos: crate::bytecode::lookup_line(
                        crate::bytecode::template::bytes_of(self.heap, debug.lines),
                        pc,
                    ),
                    native: false,
                    construct,
                });
            }
            let cont = Continuation::from_flags(flags);
            // A generated builtin at a conversion site (D3260): its frame lies
            // between this one and the caller.
            if let Continuation::RetryCall(stash) = cont {
                let argc = self.get(stash + 2).as_int().unwrap_or(0) as u32;
                if let Some(g) = self.get(stash - 2 - argc).as_object() {
                    let skipping = below.is_some();
                    if below == Some(g) {
                        below = None;
                    }
                    if !skip_prelude && !skipping && (out.len() as u32) < limit {
                        out.push_out(self.native_frame(g));
                    }
                }
            }
            if cont.is_bottom() || out.len() as u32 >= limit {
                break;
            }
            let ret_pc = self.get(hp + frame::RET_PC).as_int().unwrap_or(1) as u32;
            pc = if cont.is_retry() {
                ret_pc
            } else {
                ret_pc.saturating_sub(1)
            };
            let prev_bp = self.get(hp + frame::PREV_BP).as_int().unwrap_or(0) as u32;
            hp = self.get(hp + frame::PREV_HP).as_int().unwrap_or(0) as u32;
            bp = prev_bp;
        }
        if below.is_some() {
            // constructorOpt was not on the stack.
            out.clear();
        }
        out
    }

    /// `at name (native)` for the builtin function `f`.
    fn native_frame(&self, f: Obj) -> TraceFrame {
        TraceFrame {
            func: Some(f),
            name: self.installed_name(f),
            file: None,
            pos: None,
            native: true,
            construct: false,
        }
    }

    /// `f`'s own `name` when it is a data property holding a string (read without
    /// running code, as V8 does): a renamed function shows the name the program knows. A
    /// closure whose `name` is still the lazy one (D2445) has the compiled name: no
    /// lookup.
    fn own_name(&self, f: Obj) -> Option<Name> {
        if self.heap.cell_flags(f.offset()) & OBJ_LAZY_NAME != 0 {
            return None;
        }
        let s = self
            .heap
            .get_own_property(f, atoms::NAME)
            .and_then(|p| p.value())
            .and_then(|v| v.as_string())?;
        Some(if self.heap.str_len(s) > 0 {
            Name::Str(s)
        } else {
            Name::None
        })
    }

    /// A builtin's `name` property, if a non-empty string.
    fn installed_name(&self, f: Obj) -> Name {
        match self
            .heap
            .get_own_property(f, atoms::NAME)
            .and_then(|p| p.value())
            .and_then(|v| v.as_string())
        {
            Some(s) if self.heap.str_len(s) > 0 => Name::Str(s),
            _ => Name::None,
        }
    }

    /// The default `stack` string as code units: one `    at name (file:line:col)` line
    /// per frame.
    fn format_trace(&self, frames: &[TraceFrame]) -> Vec<u16> {
        let mut out: Vec<u16> = Vec::new();
        let lit = |out: &mut Vec<u16>, t: &str| out.extend(t.bytes().map(u16::from));
        for fr in frames {
            lit(&mut out, "    at ");
            if fr.func.is_none() {
                // The position of a parse error.
                lit(&mut out, "<input>");
            } else {
                match fr.name {
                    Name::Str(s) => out.extend(self.heap.str_units(s)),
                    Name::Eval => lit(&mut out, "<eval>"),
                    Name::None if fr.native => {}
                    Name::None => lit(&mut out, "<anonymous>"),
                }
                if fr.native {
                    lit(&mut out, " (native)\n");
                    continue;
                }
                lit(&mut out, " (");
                if let Some(file) = fr.file {
                    out.extend(self.heap.str_units(file));
                }
            }
            if let Some((l, c)) = fr.pos {
                for n in [l, c] {
                    lit(&mut out, ":");
                    let at = out.len();
                    let mut n = n;
                    loop {
                        out.insert(at, u16::from(b'0') + (n % 10) as u16);
                        n /= 10;
                        if n == 0 {
                            break;
                        }
                    }
                }
            }
            lit(&mut out, if fr.func.is_none() { "\n" } else { ")\n" });
        }
        out
    }

    /// The stack trace in QuickJS's format: one `    at name (file:line:col)` line per
    /// frame, innermost first, at most `limit` lines (`Error.stackTraceLimit`, D2030).
    /// Callers are positioned at their call (`ret_pc - 1`). Prelude frames are hidden,
    /// except installed builtin methods, which show as `at name (native)`.
    pub(crate) fn stack_trace(&self, pc: u32, limit: u32) -> String {
        let units = self.format_trace(&self.trace_frames(pc, false, None, limit, None));
        char::decode_utf16(units)
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    }

    /// The `Error.prepareStackTrace` function and the Error constructor to call it with,
    /// if it applies now (qjs's js_get_prepare_stack_trace): an own data property of the
    /// realm's Error constructor (read without running code) that is callable, with JS
    /// frames on the stack and no call of it running already.
    fn prepare_stack_trace(&mut self) -> Option<(Value, Value)> {
        if !self.has_frame() {
            return None;
        }
        let ctors = intrinsic_obj(self.heap, Intrinsic::Constructors);
        let ctor = self
            .heap
            .get_own_property(ctors, atoms::ERROR)
            .and_then(|p| p.value())?;
        let f = match self
            .heap
            .get_own_property(ctor.as_object()?, atoms::PREPARE_STACK_TRACE)
        {
            Some(Property::Data { value, .. }) => value,
            _ => return None,
        };
        if !f.as_object().is_some_and(|o| self.heap.is_callable(o)) {
            return None;
        }
        // Errors made while it runs get the default trace (qjs's in_prepare_stack_trace).
        let id = const { crate::bytecode::intrinsics::const_id("CallPrepareStackTrace") };
        let running = realm::installed_intrinsic(self.heap, id);
        let (mut bp, mut hp) = (self.bp, self.hp);
        loop {
            if self.get(bp) == running {
                return None;
            }
            let flags = self.get(hp + frame::FLAGS).as_int().unwrap_or(0);
            if Continuation::from_flags(flags).is_bottom() {
                break;
            }
            let prev_bp = self.get(hp + frame::PREV_BP).as_int().unwrap_or(0) as u32;
            hp = self.get(hp + frame::PREV_HP).as_int().unwrap_or(0) as u32;
            bp = prev_bp;
        }
        Some((f, ctor))
    }

    /// The `stack` of a new error from the current frames (the innermost at `pc`): the
    /// default string, or with `Error.prepareStackTrace` a pending record (module doc).
    /// `skip_prelude` and `below` as for [`Exec::trace_frames`]; `input` the position of
    /// a parse error in dynamic code (qjs's first `<input>` frame).
    pub(crate) fn new_stack(
        &mut self,
        pc: u32,
        skip_prelude: bool,
        below: Option<Obj>,
        input: Option<(u32, u32)>,
    ) -> Result<Value, HeapError> {
        let limit = realm::stack_trace_limit(self.heap);
        let prepare = self.prepare_stack_trace();
        let frames = self.trace_frames(pc, skip_prelude, below, limit, input);
        let default = Value::string(self.heap.alloc_utf16(&self.format_trace(&frames))?);
        let Some((f, ctor)) = prepare else {
            return Ok(default);
        };
        let proto = intrinsic_obj(self.heap, Intrinsic::CallSiteProto);
        let mut sites = crate::buf::vec_with_capacity(frames.len());
        for fr in &frames {
            let site = self.heap.alloc_object(
                ObjectClass::CallSite,
                Some(proto),
                ObjectClass::CallSite.slots(),
            )?;
            let name = match fr.name {
                Name::None => Value::NULL,
                Name::Str(s) => Value::string(s),
                Name::Eval => Value::string(self.heap.alloc_str("<eval>")?),
            };
            let file = match (fr.func, fr.file) {
                (None, _) => Value::string(self.heap.alloc_str("<input>")?),
                (_, Some(f)) => Value::string(f),
                (_, None) => Value::NULL,
            };
            let (line, col) = fr.pos.unwrap_or((0, 0));
            let func = fr.func.map_or(Value::NULL, Value::object);
            for (i, v) in [
                func,
                name,
                file,
                Value::int(line as i32),
                Value::int(col as i32),
                Value::bool(fr.native),
                Value::bool(fr.construct),
            ]
            .into_iter()
            .enumerate()
            {
                self.heap.set_object_slot(site, i as u32, v);
            }
            sites.push_out(Value::object(site));
        }
        let array_proto = intrinsic_obj(self.heap, Intrinsic::ArrayProto);
        let sites = self.heap.new_array_from_values(Some(array_proto), &sites)?;
        let r = self.heap.alloc_record(pending::RECORD_KIND, None, 0)?;
        self.heap
            .set_object_slot(r, PENDING_SITES, Value::object(sites));
        self.heap.set_object_slot(r, PENDING_DEFAULT, default);
        self.heap.set_object_slot(r, PENDING_PREPARE, f);
        self.heap.set_object_slot(r, PENDING_CTOR, ctor);
        Ok(Value::object(r))
    }

    /// Records the stack of the error `e` from the current frames, the innermost at `pc`.
    pub(crate) fn set_stack(&mut self, e: Value, pc: u32) -> Result<(), HeapError> {
        self.set_stack_at(e, pc, None)
    }

    /// [`Exec::set_stack`], with the position of a parse error in dynamic code.
    pub(crate) fn set_stack_at(
        &mut self,
        e: Value,
        pc: u32,
        input: Option<(u32, u32)>,
    ) -> Result<(), HeapError> {
        let Some(o) = e.as_object() else {
            return Ok(());
        };
        let v = self.new_stack(pc, false, None, input)?;
        realm::set_error_stack(self.heap, o, v)
    }

    /// Throws a fault at `pc` of the current frame. A thrown error whose stack is pending
    /// (D2050) first goes through `%ThrowWithStack(e)`, called as if from the faulting
    /// instruction, which runs `Error.prepareStackTrace` and throws `e` from there: the
    /// handlers that apply are those of `pc`, as for a direct throw.
    pub(super) fn throw_fault(&mut self, f: Fault, pc: u32) -> Option<Status> {
        let exc = self.fault_value(f, Some(pc));
        self.throw_finishing_stack(exc, pc)
    }

    /// Throws `exc` at `pc` of the current frame, through `%ThrowWithStack` if its stack is
    /// pending ([`Exec::throw_fault`]).
    pub(super) fn throw_finishing_stack(&mut self, exc: Value, pc: u32) -> Option<Status> {
        if is_pending_stack(self.heap, realm::error_stack_raw(self.heap, exc)) {
            let id = const { crate::bytecode::intrinsics::const_id("ThrowWithStack") };
            let throw = realm::installed_intrinsic(self.heap, id);
            let base = self.sp;
            let called = self.ensure(base + 3).and_then(|()| {
                self.push(throw);
                self.push(Value::UNDEFINED);
                self.push(exc);
                // `Retry`: unwinding back into this frame uses `pc` itself as the key.
                self.call(base, 1, Continuation::Retry(base), pc)
            });
            match called {
                Ok(_) => return None,
                Err(_) => {
                    // No room to call it: the default trace.
                    self.sp = base;
                    let v = realm::error_stack_slot(self.heap, exc);
                    if let Some(o) = exc.as_object() {
                        let _ = realm::set_error_stack(self.heap, o, v);
                    }
                }
            }
        }
        self.throw_value(exc, pc)
    }
}

/// Reads slot `i` of a CallSite (`%CallSiteSlot`): TypeError for anything else.
pub(crate) fn callsite_slot(heap: &Heap, v: Value, i: u32) -> Result<Value, Fault> {
    match v.as_object() {
        Some(o) if heap.object_class(o) == ObjectClass::CallSite && i < 7 => {
            Ok(heap.object_slot(o, i))
        }
        _ => type_error("CallSite object expected"),
    }
}
