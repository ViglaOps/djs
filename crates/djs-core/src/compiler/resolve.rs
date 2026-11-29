//! Resolution and template creation (docs/compiler.md 5.3 to 5.9, D1081).
//!
//! After the whole unit is parsed:
//!
//! 1. every name reference of every function is classified, children first: a binding
//!    of the function itself, a capture (the walk through the enclosing functions marks
//!    the binding captured and adds capture slots to every function in between), or a
//!    global; TDZ checks are decided (5.6);
//! 2. every binding gets storage: an argument slot, a local slot, a local slot holding a
//!    Box (captured bindings, D1083), or global;
//! 3. each function's phase-1 code is re-emitted into final code and written as a
//!    template, children before parents. The functions share one constant pool, the
//!    unit's (D2446).

use alloc::borrow::Cow;
use alloc::vec;
use alloc::vec::Vec;

use super::func::{Capture, FuncKind, FuncState, ScopeKind, VarId, VarKind};
use super::ts_decl::{DeclKind, EnumVal, TsDecl};
use super::{CompileOptions, PErr, PResult};
use crate::bytecode::global_decls::GlobalDecls;
use crate::bytecode::{
    CodeBuf, Label, LineTableBuilder, Op, TemplateError, TemplateParts, alloc_script,
    alloc_template_in, capture_desc, func_flags, special,
};
use crate::heap::cells::FuncTemplate;
use crate::heap::{Atom, Heap, Ref};
use crate::lexer::LineTable;
use crate::value::Value;

/// The constant pool of a compilation unit (D2446): every template of the unit refers to
/// the same `ValueArray`, so a string or number used by many functions (an error message,
/// a property name passed as a string) is stored once, and the unit pays one cell header.
/// Strings are shared by content, numbers by bits; the runs of a tagged template site
/// and the global declaration list stay private and contiguous.
#[derive(Default)]
struct UnitPool {
    values: Vec<Value>,
    /// Open addressing over the shared constants' hashes: `(hash, index + 1)`, index 0
    /// empty. The hash is kept so that growing the table hashes nothing again: a
    /// megabyte string constant was hashed again at every doubling (0198). (A `BTreeMap` here cost 16 KB of wasm.)
    table: Vec<(u32, u32)>,
    shared: u32,
}

impl UnitPool {
    fn hash(heap: &Heap, v: Value) -> u32 {
        match v.as_string() {
            // A long flat string by its length and ~256 sampled units: a megabyte literal
            // is compared on a match instead of hashed whole (0198).
            Some(s) if heap.str_len(s) > 1024 => match heap.str_view(s) {
                Some(view) => (0..view.len())
                    .step_by(view.len() / 256)
                    .fold(view.len() as u32, |h, i| {
                        (h ^ u32::from(view.get(i))).wrapping_mul(0x0100_0193)
                    }),
                None => heap.str_hash_uncached(s),
            },
            Some(s) => heap.str_hash_uncached(s),
            None => {
                let b = v.to_bits();
                ((b ^ (b >> 29)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as u32
            }
        }
    }

    fn same(heap: &Heap, a: Value, b: Value) -> bool {
        match (a.as_string(), b.as_string()) {
            (Some(x), Some(y)) => heap.str_eq(x, y),
            (None, None) => a.to_bits() == b.to_bits(),
            _ => false,
        }
    }

    /// The index of a shared constant (a string or a number).
    fn intern(&mut self, heap: &Heap, v: Value) -> u32 {
        if 2 * (self.shared as usize + 1) > self.table.len() {
            let mut bigger = vec![(0u32, 0u32); (self.table.len() * 2).max(64)];
            for &(h, e) in self.table.iter().filter(|e| e.1 != 0) {
                let mask = bigger.len() - 1;
                let mut b = h as usize & mask;
                while bigger[b].1 != 0 {
                    b = (b + 1) & mask;
                }
                bigger[b] = (h, e);
            }
            self.table = bigger;
        }
        let mask = self.table.len() - 1;
        let h = Self::hash(heap, v);
        let mut b = h as usize & mask;
        loop {
            match self.table[b] {
                (_, 0) => break,
                (h2, e) if h2 == h && Self::same(heap, self.values[e as usize - 1], v) => {
                    return e - 1;
                }
                _ => b = (b + 1) & mask,
            }
        }
        self.values.push(v);
        self.table[b] = (h, self.values.len() as u32);
        self.shared += 1;
        self.values.len() as u32 - 1
    }

    /// Appends private constants; returns the index of the first.
    fn append(&mut self, vs: &[Value]) -> u32 {
        let start = self.values.len() as u32;
        self.values.extend_from_slice(vs);
        start
    }
}

/// Where a binding lives.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Storage {
    /// Never referenced pseudo-bindings.
    None,
    Local(u16),
    /// A local slot holding the Box of a captured binding.
    Box(u16),
    Arg(u16),
    /// Script top-level declarations.
    Global,
    /// A module's top-level binding: capture `.0` of the module closure, its environment
    /// entry (compiler/module.rs).
    Env(u16),
    /// A prelude function in the realm's prelude function table, which has `len` entries
    /// (D2440).
    Builtin {
        idx: u16,
        len: u16,
    },
}

/// What a name reference resolved to.
#[derive(Clone, Copy, Debug)]
enum Target {
    Var(VarId),
    Capture(u16),
    /// A prelude function of function `func` (`Storage::Builtin`), from an inner one.
    Builtin {
        func: u32,
        var: VarId,
    },
    Global,
    /// A member of a TypeScript enum or namespace (compiler/ts_decl.rs): a property of
    /// the object that reference `.0` (to the closure's parameter) loads.
    Member(u32),
    /// Slot `.0` of the prelude function table (a resolved `Builtin`).
    Slot(u16),
}

#[derive(Clone, Copy, Debug)]
struct Resolved {
    target: Target,
    /// The binding is immutable (`const`, a named function expression's name).
    immutable: bool,
    /// A TDZ check is needed (5.6).
    check: bool,
    /// `let`/`const`: initialization of a global one is `init_global_lex`.
    lexical: bool,
    /// The binding holds this TypeScript enum or namespace (const enum folding).
    decl: Option<u32>,
}

/// A bytecode buffer's error: out of memory (0322), else a compiler bug.
fn code_error(e: crate::bytecode::CodeError) -> PErr {
    match e {
        crate::bytecode::CodeError::Heap(e) => e.into(),
        e => internal(&crate::detail::detail("bytecode", &e)),
    }
}

pub(super) fn internal(what: &str) -> PErr {
    PErr::syntax(
        0,
        Cow::Owned(crate::text::cat!("internal compiler error: ", what)),
    )
}

/// Resolves all functions of the unit and writes their templates. `funcs` is indexed
/// by function id; id 0 is the top level.
#[allow(clippy::too_many_arguments)]
pub(super) fn finish(
    heap: &mut Heap,
    src: &[u8],
    opts: &CompileOptions<'_>,
    atom_undefined: Atom,
    mut funcs: Vec<FuncState>,
    decls: &[TsDecl],
    builtin_names: Option<&mut Vec<Atom>>,
) -> PResult<Ref> {
    // 1. Classify references, children first. (Member references add a reference to
    // their namespace parameter, classified in turn.)
    let mut resolved: Vec<Vec<Resolved>> = (0..funcs.len()).map(|_| Vec::new()).collect();
    for id in (0..funcs.len()).rev() {
        let mut r = 0;
        while r < funcs[id].refs.len() {
            let res = classify(&mut funcs, id, r, decls, opts.privileged);
            resolved[id].push(res);
            r += 1;
        }
    }

    // 2. Storage.
    let builtins = funcs
        .iter()
        .flat_map(|f| f.vars.iter())
        .filter(|v| v.builtin)
        .count();
    let builtins = u16::try_from(builtins).map_err(|_| internal("too many prelude functions"))?;
    let mut next_builtin = 0;
    // The debug name of construct temporaries (D2732), which bind integer atoms.
    let temp_name = if funcs.iter().any(|f| f.temps > 0) {
        heap.atom_str("<temp>")?
    } else {
        Atom::NULL
    };
    let storages: Vec<(Vec<Storage>, Vec<Atom>)> = funcs
        .iter()
        .map(|f| assign_storage(f, &mut next_builtin, builtins, temp_name))
        .collect();
    for (s, _) in &storages {
        if s.len() > u16::MAX as usize {
            return Err(PErr::syntax(0, Cow::Borrowed("too many local variables")));
        }
    }
    if let Some(names) = builtin_names {
        names.clear();
        for (f, (s, _)) in funcs.iter().zip(&storages) {
            for (v, st) in f.vars.iter().zip(s) {
                if let Storage::Builtin { .. } = st {
                    names.push(v.name);
                }
            }
        }
    }
    // References to another function's prelude function name its table slot.
    for res in resolved.iter_mut().flatten() {
        if let Target::Builtin { func, var } = res.target {
            match storages[func as usize].0[var as usize] {
                Storage::Builtin { idx, .. } => res.target = Target::Slot(idx),
                _ => return Err(internal("prelude function without a table slot")),
            }
        }
    }

    // 3. Templates, children first.
    let script = {
        let name = heap.alloc_str(opts.filename)?;
        // Privileged code (the prelude) keeps no source text: its functions print as
        // native code, and the text would be a quarter of the base image (D1340).
        // UTF-8, as compiled (D2992): toString and snapshots slice it.
        let source = (!opts.privileged && core::str::from_utf8(src).is_ok()).then_some(src);
        let params = if opts.goal == super::Goal::AsyncBody && !opts.params.is_empty() {
            // (Not `join`: its generic copy is a kilobyte of wasm.)
            let mut joined = alloc::string::String::new();
            for (i, p) in opts.params.iter().enumerate() {
                if i > 0 {
                    joined.push(',');
                }
                joined.push_str(p);
            }
            Some(heap.alloc_str(&joined)?)
        } else {
            None
        };
        alloc_script(heap, name, source, opts.bits(), params)?
    };
    let line_table = LineTable::new(src);
    // Two constant pools (D2446): the top level's (it runs once, and its constants need
    // not live as long as the functions it creates) and one the other functions share.
    let mut pools = [UnitPool::default(), UnitPool::default()];
    let mut templates: Vec<Ref> = vec![Ref::NULL; funcs.len()];
    let mut scratch = Scratch::default();
    for id in (0..funcs.len()).rev() {
        let f = &mut funcs[id];
        let parent_storage = f.parent.map(|(p, _)| &storages[p as usize].0);
        let mut phase1 = core::mem::take(&mut f.code).finish().map_err(code_error)?;
        let f = &funcs[id];
        let t = emit_function(
            heap,
            f,
            &mut phase1,
            &resolved[id],
            &storages[id],
            parent_storage,
            &templates,
            atom_undefined,
            decls,
            // Privileged code (the prelude) keeps no line tables or local names: its
            // frames show as `(native)` or not at all in stack traces, and it has no
            // TDZ errors to name (D1430).
            (!opts.privileged).then_some(&line_table),
            opts.privileged,
            src,
            script,
            &mut pools[usize::from(id != 0)],
            &mut scratch,
        )?;
        templates[id] = t;
    }
    set_pool(heap, &pools[1], &templates[1..])?;
    set_pool(heap, &pools[0], &templates[..1])?;
    Ok(templates[0])
}

/// Writes `pool` into a `ValueArray` and makes it the constants of `templates`.
fn set_pool(heap: &mut Heap, pool: &UnitPool, templates: &[Ref]) -> PResult<()> {
    if pool.values.is_empty() {
        return Ok(());
    }
    let n = pool.values.len() as u32;
    let consts = heap.alloc_value_array(n)?;
    heap.arena_mut()
        .set(consts, crate::heap::cells::ValueArray::LEN, n);
    for (i, &v) in pool.values.iter().enumerate() {
        heap.value_array_set(consts, i as u32, v);
    }
    for &t in templates {
        heap.arena_mut().set(t.0, FuncTemplate::CONSTS, Ref(consts));
    }
    Ok(())
}

/// Classifies reference `r` of function `id`, walking into enclosing functions for
/// free names (adding capture slots on the way).
fn classify(
    funcs: &mut [FuncState],
    id: usize,
    r: usize,
    decls: &[TsDecl],
    privileged: bool,
) -> Resolved {
    let nr = funcs[id].refs[r];
    // A member of the namespace of function `f`'s closure: a property of its
    // parameter, reached from the reference's own scope.
    let member = |funcs: &mut [FuncState], f: usize| -> Option<Resolved> {
        let decl = &decls[funcs[f].ns? as usize];
        let m = decl.members.iter().find(|m| m.name == nr.atom)?;
        funcs[id].refs.push(super::func::NameRef {
            atom: decl.param,
            scope: nr.scope,
            pos: nr.pos,
            init: false,
        });
        Some(Resolved {
            target: Target::Member((funcs[id].refs.len() - 1) as u32),
            immutable: false,
            check: false,
            lexical: false,
            decl: m.child,
        })
    };
    if let Some(v) = funcs[id].lookup(nr.scope, nr.atom) {
        let var = &mut funcs[id].vars[v as usize];
        var.used = true;
        let immutable = var.kind.is_immutable();
        let lexical = var.kind.is_lexical();
        let decl = var.ts_decl;
        if var.global {
            return Resolved {
                target: Target::Global,
                immutable,
                check: false,
                lexical,
                decl,
            };
        }
        let check = !nr.init && needs_check(&funcs[id], v, nr.pos);
        return Resolved {
            target: Target::Var(v),
            immutable,
            check,
            lexical,
            decl,
        };
    }
    if let Some(m) = member(funcs, id) {
        return m;
    }
    // A free name: find the enclosing function that binds it.
    let mut path = vec![id];
    let mut at = funcs[id].parent;
    while let Some((pf, ps)) = at {
        let pf = pf as usize;
        let Some(v) = funcs[pf].lookup(ps, nr.atom) else {
            if let Some(m) = member(funcs, pf) {
                return m;
            }
            path.push(pf);
            at = funcs[pf].parent;
            continue;
        };
        {
            let var = &mut funcs[pf].vars[v as usize];
            if var.global {
                return Resolved {
                    target: Target::Global,
                    immutable: var.kind.is_immutable(),
                    check: false,
                    lexical: var.kind.is_lexical(),
                    decl: var.ts_decl,
                };
            }
            let decl = var.ts_decl;
            var.used = true;
            // A function declared at the top of the prelude's wrapper function (a child
            // of the Script, run once): its closure is made once, so the realm's table
            // holds it instead of a Box every caller captures (D2440).
            if privileged
                && var.kind == VarKind::Func
                && funcs[pf].parent.is_some_and(|(p, _)| p == 0)
            {
                let var = &mut funcs[pf].vars[v as usize];
                var.builtin = true;
                return Resolved {
                    target: Target::Builtin {
                        func: pf as u32,
                        var: v,
                    },
                    immutable: false,
                    check: false,
                    lexical: false,
                    decl,
                };
            }
            let var = &mut funcs[pf].vars[v as usize];
            var.captured = true;
            let immutable = var.kind.is_immutable();
            // Closures may run at any time: lexical bindings are always checked
            // through captures (and parameters of non-simple lists, whose defaults can
            // create closures before later parameters are initialized).
            let check =
                var.kind.is_lexical() || (var.kind == VarKind::Param && !funcs[pf].simple_params);
            // The function directly inside `pf` takes the parent's Box (a module's
            // environment entry: the module closure's capture); each one below takes its
            // parent's capture.
            let mut cap = match var.env() {
                Some(e) => Capture::Outer(e),
                None => Capture::Local(v),
            };
            let mut slot = 0;
            for &f in path.iter().rev() {
                slot = funcs[f].capture_slot(cap, nr.atom);
                cap = Capture::Outer(slot);
            }
            return Resolved {
                target: Target::Capture(slot),
                immutable,
                check,
                lexical: false,
                decl,
            };
        }
    }
    Resolved {
        target: Target::Global,
        immutable: false,
        check: false,
        lexical: false,
        decl: None,
    }
}

/// Whether an access at `pos` to binding `v` in its own function needs a TDZ check
/// (docs/compiler.md 5.6).
fn needs_check(f: &FuncState, v: VarId, pos: u32) -> bool {
    let var = &f.vars[v as usize];
    let tdz = var.kind.is_lexical() || (var.kind == VarKind::Param && !f.simple_params);
    if !tdz || var.global {
        // Globals are checked at run time by the global ops.
        return false;
    }
    pos < var.init_end || f.scopes[var.scope as usize].kind == ScopeKind::Switch
}

/// Storage for every binding of `f`, and the local slot names. Prelude functions
/// (`Var::builtin`) take the next of the `builtins` table slots.
fn assign_storage(
    f: &FuncState,
    next_builtin: &mut u16,
    builtins: u16,
    temp_name: Atom,
) -> (Vec<Storage>, Vec<Atom>) {
    let mut storage = crate::buf::vec_with_capacity(f.vars.len());
    let mut names = Vec::new();
    for v in &f.vars {
        let pseudo = v.kind.is_pseudo();
        storage.push(if let Some(e) = v.env() {
            Storage::Env(e)
        } else if v.global {
            Storage::Global
        } else if v.builtin {
            *next_builtin += 1;
            Storage::Builtin {
                idx: *next_builtin - 1,
                len: builtins,
            }
        } else if pseudo && !v.used {
            Storage::None
        } else if v.kind == VarKind::Param && f.simple_params && !v.captured {
            Storage::Arg(v.param)
        } else {
            names.push(if v.kind == VarKind::Temp {
                temp_name
            } else {
                v.name
            });
            let slot = (names.len() - 1) as u16;
            if v.captured {
                Storage::Box(slot)
            } else {
                Storage::Local(slot)
            }
        });
    }
    (storage, names)
}

/// Handlers whose depth is relative to a label (`HandlerLabels::depth_from`) get their
/// absolute depth from the final code. Reachability is found from the entry: a handler
/// becomes an entry point of the stack walk (at its depth, relative ones from their
/// anchor's) once code in its region is reached, which repeats until nothing changes (a
/// pattern in a catch block of a pattern default...). Handlers never reached are
/// dropped (D2960): they sit in dead code (a pattern after `return`, 0210), where an
/// anchor has no depth and a handler in dead code would make more dead code look live.
fn resolve_relative_depths(
    f: &FuncState,
    code: &crate::bytecode::Code,
    handlers: &mut Vec<crate::bytecode::Handler>,
) -> PResult<()> {
    let unknown = crate::bytecode::UNKNOWN_DEPTH;
    if f.handlers.iter().all(|h| h.depth_from.is_none()) {
        return Ok(());
    }
    for h in handlers.iter_mut() {
        h.depth = unknown;
    }
    let mut left = handlers.len();
    let mut changed = true;
    while left > 0 && changed {
        changed = false;
        let depths = crate::bytecode::stack_depths(&code.code, handlers)
            .map_err(|e| internal(&crate::detail::detail("stack depths", &e)))?;
        let known = |pc: u32| depths.get(pc as usize).copied().filter(|&d| d != unknown);
        for (out, h) in handlers.iter_mut().zip(&f.handlers) {
            if out.depth != unknown || (out.start..out.end).all(|pc| known(pc).is_none()) {
                continue;
            }
            // A relative handler's anchor precedes its region in the same code.
            let base = match h.depth_from {
                Some(l) => code
                    .label_pos(l)
                    .and_then(known)
                    .ok_or_else(|| internal("unreachable relative handler depth"))?,
                None => 0,
            };
            out.depth = base + h.depth;
            left -= 1;
            changed = true;
        }
    }
    handlers.retain(|h| h.depth != unknown);
    Ok(())
}

/// Stores the value on top of the stack into a binding being initialized.
fn emit_init(out: &mut CodeBuf, storage: Storage, atom: Atom, lexical: bool) {
    match storage {
        Storage::Local(s) => out.put_loc(s),
        Storage::Box(s) => out.put_box(s),
        Storage::Arg(a) => out.put_arg(a),
        Storage::Global if lexical => out.init_global_lex(atom),
        Storage::Global => out.put_global(atom, 0),
        Storage::None => out.drop(),
        Storage::Builtin { idx, len } => out.put_builtin(idx, len),
        Storage::Env(c) if crate::EMBED => out.put_cap(c),
        Storage::Env(_) => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_function(
    heap: &mut Heap,
    f: &FuncState,
    phase1: &mut crate::bytecode::Phase1Code,
    resolved: &[Resolved],
    (storage, names): &(Vec<Storage>, Vec<Atom>),
    parent_storage: Option<&Vec<Storage>>,
    templates: &[Ref],
    atom_undefined: Atom,
    decls: &[TsDecl],
    line_table: Option<&LineTable>,
    privileged: bool,
    src: &[u8],
    script: Ref,
    pool: &mut UnitPool,
    scratch: &mut Scratch,
) -> PResult<Ref> {
    // Suspension sites (D2563): phase-1 index and position in the code before jump
    // shortening of each emitted `await`/`yield`.
    let mut needs_uninit = vec![false; f.vars.len()];
    for r in resolved {
        if let (Target::Var(v), true) = (r.target, r.check) {
            needs_uninit[v as usize] = true;
        }
    }

    let all: Vec<crate::bytecode::Insn> = core::mem::take(&mut phase1.insns)
        .into_iter()
        .enumerate()
        .map(|(i, p)| p.insn(i as u32))
        .collect();
    let estimate = all.len() * 3;
    let mut label_count = phase1.label_count;
    let all = super::peephole::simplify(all, &mut label_count);
    let mut out = CodeBuf::with_labels(label_count);
    out.reserve(estimate + 16);

    // ---- Prologue (docs/compiler.md 5.5, 5.7).
    if f.kind == FuncKind::Script {
        let mut decls = GlobalDecls::default();
        for v in f.vars.iter().filter(|v| v.global) {
            match v.kind {
                VarKind::Var => decls.vars.push(v.name),
                VarKind::Func => decls.funcs.push(v.name),
                VarKind::Let => decls.lets.push(v.name),
                VarKind::Const => decls.consts.push(v.name),
                _ => {}
            }
        }
        if !decls.is_empty() {
            let idx = pool.append(&decls.encode());
            out.global_decls(idx);
        }
    }
    for &p in &f.params {
        match storage[p as usize] {
            Storage::Box(s) if f.simple_params => {
                out.get_arg(f.vars[p as usize].param);
                out.new_box_init(s);
            }
            // Non-simple lists: the phase-1 code initializes them in order.
            Storage::Box(s) => out.new_box(s),
            Storage::Local(s) if needs_uninit[p as usize] => out.set_loc_uninit(s),
            _ => {}
        }
    }
    let pseudo = [
        (f.this_var, special::THIS),
        (f.arguments_var, special::ARGUMENTS),
        (f.new_target_var, special::NEW_TARGET),
        (f.func_name_var, special::ACTIVE_FUNCTION),
        (f.home_var, special::HOME_OBJECT),
        (f.active_var, special::ACTIVE_FUNCTION),
    ];
    for (var, kind) in pseudo {
        if let Some(v) = var {
            let st = storage[v as usize];
            match st {
                Storage::Local(s) => {
                    out.special_object(kind);
                    out.put_loc(s);
                }
                Storage::Box(s) => {
                    out.special_object(kind);
                    out.new_box_init(s);
                }
                _ => {}
            }
        }
    }
    for (i, v) in f.vars.iter().enumerate() {
        // Captured `var`s of the function scope start as `undefined` in their Box.
        if v.kind == VarKind::Var
            && let Storage::Box(s) = storage[i]
        {
            out.undefined();
            out.new_box_init(s);
        }
    }

    // ---- Re-emit.
    let mut lines = core::mem::take(&mut scratch.lines);
    lines.clear();
    let mut li = 0;
    // The line table entries of phase-1 instructions up to `pc` start at the current
    // position of `out` (the last one wins).
    let flush = |out: &CodeBuf, li: &mut usize, lines: &mut Vec<(u32, u32)>, pc: u32| {
        while *li < f.lines.len() && f.lines[*li].0 <= pc {
            let entry = (out.pos(), f.lines[*li].1);
            match lines.last_mut() {
                // (`>`: the emitter may fold an instruction into the previous one,
                // D2443.)
                Some(last) if last.0 >= entry.0 => *last = entry,
                _ => lines.push(entry),
            }
            *li += 1;
        }
    };
    let mut i = 0;
    // After an instruction without fallthrough, code up to the next label is
    // unreachable (the `return_undef` after a function's last `return`): not emitted.
    let mut dead = false;
    while i < all.len() {
        let insn = all[i];
        i += 1;
        if dead && insn.op != Op::Label {
            continue;
        }
        dead = insn.info().no_fallthrough();
        flush(&out, &mut li, &mut lines, insn.pc);
        match insn.op {
            Op::NameGet | Op::NamePut | Op::NameSet | Op::NameInit | Op::NameTypeof => {
                let r = insn.imm(0) as usize;
                let atom = f.refs[r].atom;
                // A loop's step on its temporaries (D2732): `get it; get next; iter_next`
                // with `next` in the local after `it`'s is one `iter_next_loc`.
                if insn.op == Op::NameGet
                    && let [get, step, ..] = all[i..]
                    && get.op == Op::NameGet
                    && step.op == Op::IterNext
                    && let Some(s) = unchecked_local(storage, resolved[r])
                    && unchecked_local(storage, resolved[get.imm(0) as usize]) == Some(s + 1)
                {
                    // (Its position is marked before the first `get`.)
                    out.iter_next_loc(s, Label(step.imm(0)));
                    i += 2;
                    continue;
                }
                // `i++;` / `++i;` on an unchecked local: `get_loc; inc; put_loc` in place.
                if insn.op == Op::NameGet
                    && let [upd, put, ..] = all[i..]
                    && matches!(upd.op, Op::Inc | Op::Dec)
                    && matches!(put.op, Op::NamePut | Op::NameSet)
                    && let Some(s) = unchecked_local(storage, resolved[r])
                    && unchecked_local(storage, resolved[put.imm(0) as usize]) == Some(s)
                    && !resolved[put.imm(0) as usize].immutable
                {
                    // Errors point at the update (the operator), as for `inc`.
                    flush(&out, &mut li, &mut lines, upd.pc);
                    if upd.op == Op::Inc {
                        out.inc_loc(s);
                    } else {
                        out.dec_loc(s);
                    }
                    if put.op == Op::NameSet {
                        out.get_loc(s);
                    }
                    i += 2;
                    continue;
                }
                // `x = v; ... x`, `const p = f(); if (p ...)`: keep the stored value
                // (unless the read starts an `inc_loc`).
                if matches!(insn.op, Op::NamePut | Op::NameInit)
                    && let Some(get) = all.get(i)
                    && get.op == Op::NameGet
                    && !all
                        .get(i + 1)
                        .is_some_and(|u| matches!(u.op, Op::Inc | Op::Dec))
                    && (!resolved[r].immutable || insn.op == Op::NameInit)
                    && let Some(s) = unchecked_local(storage, resolved[r])
                    && unchecked_local(storage, resolved[get.imm(0) as usize]) == Some(s)
                {
                    flush(&out, &mut li, &mut lines, get.pc);
                    out.set_loc(s);
                    i += 1;
                    continue;
                }
                // `v === undefined`
                if insn.op == Op::NameGet
                    && atom == atom_undefined
                    && matches!(resolved[r].target, Target::Global)
                    && let Some(cmp) = all.get(i)
                    && matches!(cmp.op, Op::StrictEq | Op::StrictNe)
                {
                    let jump = all.get(i + 1).filter(|j| {
                        matches!(j.op, Op::JumpIfFalse | Op::JumpIfTrue) && cmp.op == Op::StrictNe
                    });
                    if cmp.op == Op::StrictEq || jump.is_some() {
                        flush(&out, &mut li, &mut lines, cmp.pc);
                        out.is_undefined();
                        i += 1;
                        if let Some(j) = jump {
                            // `!==`: the inverted jump.
                            let inv = if j.op == Op::JumpIfFalse {
                                Op::JumpIfTrue
                            } else {
                                Op::JumpIfFalse
                            };
                            out.emit_insn(&j.with_op(inv));
                            i += 1;
                        }
                        continue;
                    }
                }
                if insn.op == Op::NameGet
                    && let Some(d) = resolved[r].decl
                    && let Some((v, n)) = fold_const_enum(decls, d, &all[i..])
                {
                    // `CE.A`, `N.CE.A` of a const enum: the member's value (as tsc).
                    match v {
                        EnumVal::Num(x) => emit_number(heap, &mut out, pool, *x),
                        EnumVal::Str(units) => {
                            let s = if units.iter().all(|&u| u <= 0xFF) {
                                let b: Vec<u8> = units.iter().map(|&u| u as u8).collect();
                                heap.alloc_latin1(&b)?
                            } else {
                                heap.alloc_utf16(units)?
                            };
                            let idx = pool.intern(heap, Value::string(s));
                            out.push_const(idx);
                        }
                    }
                    i += n;
                    continue;
                }
                if let Target::Member(obj) = resolved[r].target {
                    let obj = obj as usize;
                    let load = |out: &mut CodeBuf| {
                        let a = f.refs[obj].atom;
                        emit_name(out, storage, Op::NameGet, a, resolved[obj], atom_undefined);
                    };
                    match insn.op {
                        Op::NameGet | Op::NameTypeof => {
                            load(&mut out);
                            out.get_field(atom, 0);
                        }
                        Op::NameSet => {
                            out.dup();
                            load(&mut out);
                            out.swap();
                            out.put_field(atom, 0);
                        }
                        _ => {
                            load(&mut out);
                            out.swap();
                            out.put_field(atom, 0);
                        }
                    }
                    continue;
                }
                if matches!(insn.op, Op::NamePut | Op::NameSet | Op::NameInit)
                    && builtin_slot(storage, resolved[r]).is_some()
                {
                    return Err(internal("assignment to a prelude function"));
                }
                // A known builtin (D3300): its value, then a jump over the lookup.
                if insn.op == Op::NameGet
                    && !privileged
                    && matches!(resolved[r].target, Target::Global)
                {
                    emit_known(heap, &mut out, atom, all.get(i));
                }
                emit_name(
                    &mut out,
                    storage,
                    insn.op,
                    atom,
                    resolved[r],
                    atom_undefined,
                );
            }
            Op::EnterScope => {
                let s = insn.imm(0) as usize;
                let scope = &f.scopes[s];
                for &v in &scope.vars {
                    let var = &f.vars[v as usize];
                    if matches!(
                        var.kind,
                        VarKind::PrivateName | VarKind::PrivateMethod | VarKind::PrivateAccessor
                    ) {
                        // A new private symbol per class evaluation (D1400).
                        use crate::heap::cells::flags::{SYM_PRIVATE_METHOD, SYM_PRIVATE_READONLY};
                        let method = match var.kind {
                            VarKind::PrivateName => 0,
                            VarKind::PrivateMethod => SYM_PRIVATE_METHOD | SYM_PRIVATE_READONLY,
                            _ => SYM_PRIVATE_METHOD,
                        } as u8;
                        match storage[v as usize] {
                            Storage::Box(slot) => {
                                out.private_symbol(var.name, method);
                                out.new_box_init(slot);
                            }
                            Storage::Local(slot) => {
                                out.private_symbol(var.name, method);
                                out.put_loc(slot);
                            }
                            _ => {}
                        }
                        continue;
                    }
                    if var.kind == VarKind::Hidden {
                        if let Storage::Box(slot) = storage[v as usize] {
                            out.new_box(slot);
                        }
                        continue;
                    }
                    // Parameters, `var`s and the pseudo-bindings are set up in the prologue.
                    if !matches!(
                        var.kind,
                        VarKind::Let | VarKind::Const | VarKind::Func | VarKind::CatchParam
                    ) || var.global
                    {
                        continue;
                    }
                    match storage[v as usize] {
                        Storage::Box(slot)
                            if var.kind.is_lexical() || var.kind == VarKind::CatchParam =>
                        {
                            out.new_box(slot)
                        }
                        Storage::Box(slot) => {
                            out.undefined();
                            out.new_box_init(slot);
                        }
                        Storage::Local(slot) if needs_uninit[v as usize] => {
                            out.set_loc_uninit(slot)
                        }
                        _ => {}
                    }
                }
                // `var`s named like a parameter (a separate var scope, D1820).
                for &(v, p) in &scope.copies {
                    match storage[p as usize] {
                        Storage::Local(s) => out.get_loc(s),
                        Storage::Box(s) => out.get_box(s),
                        Storage::Arg(a) => out.get_arg(a),
                        _ => out.undefined(),
                    }
                    emit_init(
                        &mut out,
                        storage[v as usize],
                        f.vars[v as usize].name,
                        false,
                    );
                }
                // Hoisted function declarations (docs/compiler.md 5.5); a module's
                // top-level ones exist from linking on.
                for &(v, child) in &scope.funcs {
                    if crate::EMBED && matches!(storage[v as usize], Storage::Env(_)) {
                        continue;
                    }
                    out.fclosure(child);
                    let var = &f.vars[v as usize];
                    emit_init(&mut out, storage[v as usize], var.name, false);
                }
            }
            Op::IterScope => {
                // CreatePerIterationEnvironment: fresh Boxes for captured bindings.
                let s = insn.imm(0) as usize;
                for &v in &f.scopes[s].vars {
                    if let Storage::Box(slot) = storage[v as usize] {
                        out.rebox(slot);
                    }
                }
            }
            // The generator/async state local (docs/compiler.md 7.7): phase-1 code holds
            // a placeholder.
            Op::GeneratorStart
            | Op::Yield
            | Op::AsyncStart
            | Op::Await
            | Op::AsyncReturn
            | Op::AsyncReject => {
                let slot = match f.state_var.map(|v| storage[v as usize]) {
                    Some(Storage::Local(s)) => s,
                    _ => return Err(internal("state op without a state local")),
                };
                match insn.op {
                    Op::GeneratorStart => out.generator_start(slot),
                    Op::Yield => out.yield_(slot),
                    Op::AsyncStart => out.async_start(slot),
                    Op::Await => out.await_(slot),
                    Op::AsyncReturn => out.async_return(slot),
                    _ => out.async_reject(slot),
                }
            }
            Op::LeaveScope => {}
            Op::Label => out.place_label(Label(insn.imm(0))),
            // The function's constants become the unit's (D2446).
            Op::PushConst => out.push_const(pool.intern(heap, f.consts[insn.imm(0) as usize])),
            Op::GetTemplateObject => {
                // The site's slot holds the start of `n, cooked x n, raw x n` (D1362):
                // copied as one run, and the slot itself is private (it caches the
                // template object).
                let local = |i: u32| f.consts[i as usize];
                let start = local(insn.imm(0)).as_int().unwrap_or(0) as u32;
                let n = local(start).as_int().unwrap_or(0) as u32;
                let run: Vec<Value> = (start..start + 1 + 2 * n).map(local).collect();
                let run_start = pool.append(&run);
                let site = pool.append(&[Value::int(run_start as i32)]);
                out.get_template_object(site);
            }
            _ => out.emit_insn(&insn),
        }
    }
    let code = out.finish().map_err(code_error)?;
    for e in &mut lines {
        e.0 = code.map_pos(e.0);
    }
    let mut handlers = crate::buf::vec_with_capacity(f.handlers.len());
    for h in &f.handlers {
        let pos = |l| {
            code.label_pos(l)
                .ok_or_else(|| internal("unplaced handler label"))
        };
        handlers.push(crate::bytecode::Handler {
            start: pos(h.start)?,
            end: pos(h.end)?,
            target: pos(h.target)?,
            depth: h.depth,
        });
    }
    resolve_relative_depths(f, &code, &mut handlers)?;

    // ---- Captures, children, line table, template.
    let capture_words = capture_words(f, parent_storage)?;
    let children: Vec<Ref> = f.children.iter().map(|&c| templates[c as usize]).collect();
    let (line_bytes, all_names) = match line_table {
        Some(line_table) => {
            let mut lt = LineTableBuilder::new();
            let mut cursor = crate::lexer::LineCursor::default();
            for &(pc, pos) in &lines {
                let (line, col) = line_table.line_col_from(src, pos, &mut cursor);
                lt.add(pc, line, col);
            }
            let mut all_names = names.clone();
            all_names.extend_from_slice(&f.capture_names);
            // Then the simple parameters, in order (they live in the frame's argument
            // slots, which no local name covers): what a snapshot's reader names a
            // waiting frame's arguments by. After the captures, so local and capture
            // indexes, and the hashes, stay as they are.
            if f.simple_params {
                for v in &f.vars {
                    if v.kind == VarKind::Param {
                        all_names.push(v.name);
                    }
                }
            }
            (lt.finish(), all_names)
        }
        None => (Vec::new(), Vec::new()),
    };
    let flags = template_flags(f, privileged);
    let params = f.param_count - u16::from(f.rest.is_some());
    let parts = TemplateParts {
        flags,
        name: f.name,
        params,
        length: f.length,
        locals: names.len() as u16,
        captures: &capture_words,
        code: &code.code,
        consts: &[],
        children: &children,
        handlers: &handlers,
        lines: &line_bytes,
        names: &all_names,
        script,
        src_start: f.src_start,
        src_end: f.src_end,
    };
    let t = alloc_template_in(heap, &parts, &mut scratch.stack).map_err(|e| match e {
        TemplateError::Heap(e) => e.into(),
        e => internal(&crate::detail::detail("template", &e)),
    });
    scratch.lines = lines;
    t
}

/// The capture descriptors of `f` (`capture_desc`).
#[inline(always)]
fn capture_words(f: &FuncState, parent_storage: Option<&Vec<Storage>>) -> PResult<Vec<u32>> {
    let mut capture_words = crate::buf::vec_with_capacity(f.captures.len());
    for &c in &f.captures {
        capture_words.push(match c {
            Capture::Outer(i) => capture_desc::outer(i),
            Capture::Local(v) => match parent_storage.map(|p| p[v as usize]) {
                Some(Storage::Box(slot)) => capture_desc::local(slot),
                other => {
                    return Err(internal(&crate::detail::detail(
                        "capture of a non-Box binding",
                        &other,
                    )));
                }
            },
        });
    }
    Ok(capture_words)
}

/// The `func_flags` of `f`'s template.
#[inline(always)]
fn template_flags(f: &FuncState, privileged: bool) -> u32 {
    let kind = match f.kind {
        // Eval code runs like a Script's top level (the embedder supplies `this`).
        FuncKind::Script | FuncKind::Eval | FuncKind::Module => func_flags::KIND_SCRIPT,
        FuncKind::AsyncBody => func_flags::KIND_ASYNC_BODY,
        FuncKind::Normal => func_flags::KIND_NORMAL,
        FuncKind::Arrow => func_flags::KIND_ARROW,
        FuncKind::Method => func_flags::KIND_METHOD,
        FuncKind::Getter => func_flags::KIND_GETTER,
        FuncKind::Setter => func_flags::KIND_SETTER,
        FuncKind::ClassCtor => func_flags::KIND_CLASS_CTOR,
        FuncKind::DerivedCtor => func_flags::KIND_DERIVED_CTOR,
        FuncKind::FieldInit | FuncKind::StaticBlock => func_flags::KIND_FIELD_INIT,
    };
    let mut flags = kind;
    if privileged {
        flags |= func_flags::PRIVILEGED;
    }
    if f.is_async {
        flags |= func_flags::ASYNC;
    }
    if f.is_generator {
        flags |= func_flags::GENERATOR;
    }
    if f.sloppy_this {
        flags |= func_flags::SLOPPY_THIS;
    }
    // Functions that use `super.x` (themselves or in arrows) get a home object slot.
    if f.home_var.is_some() {
        flags |= func_flags::HOME;
    }
    if matches!(f.kind, FuncKind::ClassCtor | FuncKind::DerivedCtor) {
        flags |= func_flags::CLASS_CTOR;
    }
    flags
}

/// Buffers reused across the functions of a unit (0096: per-function allocations were
/// a tenth of a compile).
#[derive(Default)]
struct Scratch {
    lines: Vec<(u32, u32)>,
    stack: crate::bytecode::StackScratch,
}

/// A const enum member read through the binding of declaration `d`: the
/// `get_field` chain at the start of `next` (through namespaces) and its value, with
/// the number of `get_field`s it replaces.
fn fold_const_enum<'d>(
    decls: &'d [TsDecl],
    d: u32,
    next: &[crate::bytecode::Insn],
) -> Option<(&'d EnumVal, usize)> {
    let mut cur = d as usize;
    for (n, insn) in next.iter().enumerate() {
        if insn.op != Op::GetField {
            return None;
        }
        let decl = &decls[cur];
        let m = decl.members.iter().find(|m| m.name == insn.atom(0))?;
        match decl.kind {
            DeclKind::ConstEnum => return m.value.as_ref().map(|v| (v, n + 1)),
            DeclKind::Namespace => cur = m.child? as usize,
            DeclKind::Enum => return None,
        }
    }
    None
}

/// Before a read of the global `name`, `next` the instruction after it: if the name is a
/// known builtin (interp/known.rs, D3300), emits its value from the realm's table, which
/// is there while the builtins are pristine, and a jump over the ordinary lookup that
/// follows for when they are not. With `next` the access of a known member (`Math.floor`)
/// the value is the member's (for a method call the object follows, as `this`), and the
/// jump skips that access too.
#[inline(never)]
fn emit_known(heap: &Heap, out: &mut CodeBuf, name: Atom, next: Option<&crate::bytecode::Insn>) {
    use crate::interp::known;
    let (member, method) = match next {
        Some(m) if m.op == Op::GetMethod => (m.imm(0), true),
        Some(m) if m.op == Op::GetField => (m.imm(0), false),
        _ => (known::NO_MEMBER, false),
    };
    let Some((kx, kf)) = known::lookup(heap, name, member) else {
        return;
    };
    out.get_builtin(kf);
    if kf != kx && method {
        out.get_builtin(kx);
    }
    // (`get_global`, `get_field` and `get_method` have one size and no short form.)
    let one = Op::GetGlobal.size() as u8;
    out.skip8(if kf != kx { 2 * one } else { one });
}

/// The prelude function table slot of a reference, if it resolved to one.
fn builtin_slot(storage: &[Storage], res: Resolved) -> Option<u16> {
    match res.target {
        Target::Slot(i) => Some(i),
        Target::Var(v) => match storage[v as usize] {
            Storage::Builtin { idx, .. } => Some(idx),
            _ => None,
        },
        _ => None,
    }
}

/// The local slot of a reference that resolved to a local without a TDZ check.
fn unchecked_local(storage: &[Storage], res: Resolved) -> Option<u16> {
    match res.target {
        Target::Var(v) if !res.check => match storage[v as usize] {
            Storage::Local(s) => Some(s),
            _ => None,
        },
        _ => None,
    }
}

/// Pushes a number constant (small integers inline).
fn emit_number(heap: &Heap, out: &mut CodeBuf, pool: &mut UnitPool, n: f64) {
    let i = n as i32;
    if i as f64 == n && !(n == 0.0 && n.is_sign_negative()) {
        match i8::try_from(i) {
            Ok(b) => out.push_i8(b),
            Err(_) => out.push_i32(i),
        }
        return;
    }
    out.push_const(pool.intern(heap, Value::number(n)));
}

/// The resolved form of one `name_*` op.
fn emit_name(
    out: &mut CodeBuf,
    storage: &[Storage],
    op: Op,
    atom: Atom,
    res: Resolved,
    atom_undefined: Atom,
) {
    #[derive(Clone, Copy)]
    enum At {
        Loc(u16),
        Box(u16),
        Arg(u16),
        Cap(u16),
        Builtin(u16),
        Global,
    }
    let at = match res.target {
        Target::Var(v) => match storage[v as usize] {
            Storage::Local(s) => At::Loc(s),
            Storage::Box(s) => At::Box(s),
            Storage::Arg(a) => At::Arg(a),
            Storage::Builtin { idx, .. } => At::Builtin(idx),
            Storage::Env(c) if crate::EMBED => At::Cap(c),
            Storage::Global | Storage::None | Storage::Env(_) => At::Global,
        },
        Target::Capture(c) => At::Cap(c),
        Target::Slot(i) => At::Builtin(i),
        // Handled by the caller (a property access); `Builtin` is resolved to `Slot`.
        Target::Global | Target::Member(_) | Target::Builtin { .. } => At::Global,
    };
    let lexical = res.lexical;
    let chk = res.check;
    // Reads, with or without the TDZ check.
    let get = |out: &mut CodeBuf, typeof_: bool| match at {
        At::Loc(s) if chk => out.get_loc_chk(s),
        At::Loc(s) => out.get_loc(s),
        At::Box(s) if chk => out.get_box_chk(s),
        At::Box(s) => out.get_box(s),
        At::Arg(a) => out.get_arg(a),
        At::Cap(c) if chk => out.get_cap_chk(c),
        At::Cap(c) => out.get_cap(c),
        At::Builtin(i) => out.get_builtin(i),
        At::Global => {
            // The global `undefined` is non-writable and non-configurable.
            if atom == atom_undefined && matches!(res.target, Target::Global) {
                out.undefined()
            } else if typeof_ {
                out.get_global_typeof(atom, 0)
            } else {
                out.get_global(atom, 0)
            }
        }
    };
    if res.immutable && matches!(op, Op::NamePut | Op::NameSet) {
        // Assignment to a const: TDZ first (ReferenceError), then TypeError.
        if chk || matches!(at, At::Global) {
            get(out, false);
            out.drop();
        }
        out.throw_const_assign(atom);
        return;
    }
    match op {
        Op::NameGet => get(out, false),
        Op::NameTypeof => get(out, true),
        Op::NamePut | Op::NameSet => {
            let keep = op == Op::NameSet;
            match at {
                At::Loc(s) => match (chk, keep) {
                    (true, true) => out.set_loc_chk(s),
                    (true, false) => out.put_loc_chk(s),
                    (false, true) => out.set_loc(s),
                    (false, false) => out.put_loc(s),
                },
                At::Box(s) => match (chk, keep) {
                    (true, true) => out.set_box_chk(s),
                    (true, false) => out.put_box_chk(s),
                    (false, true) => out.set_box(s),
                    (false, false) => out.put_box(s),
                },
                At::Arg(a) => {
                    if keep {
                        out.set_arg(a)
                    } else {
                        out.put_arg(a)
                    }
                }
                At::Cap(c) => match (chk, keep) {
                    (true, true) => out.set_cap_chk(c),
                    (true, false) => out.put_cap_chk(c),
                    (false, true) => out.set_cap(c),
                    (false, false) => out.put_cap(c),
                },
                At::Global => {
                    if keep {
                        out.dup();
                    }
                    out.put_global(atom, 0);
                }
                // Rejected by the caller (prelude functions are never assigned).
                At::Builtin(_) => out.nop(),
            }
        }
        Op::NameInit => match at {
            At::Loc(s) => out.put_loc(s),
            At::Box(s) => out.put_box(s),
            At::Arg(a) => out.put_arg(a),
            At::Cap(c) => out.put_cap(c),
            At::Global if lexical => out.init_global_lex(atom),
            At::Global => out.put_global(atom, 0),
            At::Builtin(_) => out.nop(),
        },
        _ => out.nop(),
    }
}
