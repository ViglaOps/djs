//! Expressions (docs/compiler.md 2.3, 3.7, 4.5).
use crate::PushOut;

use super::PResult;
use super::func::FuncKind;
use super::parser::{Parser, syntax};
use super::pattern::Binding;
use super::scan::Follow;
use crate::bytecode::{CodeBuf, Label, Phase1};
use crate::heap::Atom;
use crate::lexer::{Kw, TokenKind};

/// What an expression left on the stack, as far as the parser needs to know: whether
/// its last instruction loads a reference that an assignment, a call or `delete` can
/// turn into something else (docs/compiler.md 3.7).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Expr {
    /// A plain value.
    Value,
    /// `name_get r` was the last instruction. `restricted`: `eval` or `arguments`,
    /// which strict code cannot assign.
    Name {
        r: u32,
        pos: u32,
        restricted: bool,
    },
    /// `get_field atom` was the last instruction (`pos`: the `.` or `[`).
    Field {
        atom: Atom,
        pos: u32,
    },
    /// `get_elem` was the last instruction.
    Elem {
        pos: u32,
    },
    /// A string literal (`push_const idx` was the last instruction).
    Str {
        idx: u32,
    },
    /// `obj.#x`: `get_private_field` was the last instruction (`obj sym` under it).
    Private {
        pos: u32,
    },
    /// `super.x`: `get_super_field atom` was the last instruction (`this base`).
    SuperField {
        atom: Atom,
        pos: u32,
    },
    /// `super[k]`: `get_super_elem` was the last instruction (`this base key`).
    SuperElem {
        pos: u32,
    },
    /// A bare private name, only valid as the left operand of `in` (`name_get r` of
    /// its symbol was the last instruction).
    PrivateName {
        pos: u32,
    },
    ObjectLit,
    ArrayLit,
    /// An optional chain: never an assignment target.
    OptChain,
    /// An optional chain under `delete` that already did the delete.
    Deleted,
    /// A parenthesized optional chain that is called (`(a?.b)()`): the callee and
    /// `this` are on the stack, as `prepare_call` leaves them.
    Callee,
}

/// How call arguments ended up on the stack.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Args {
    Count(u16),
    /// One array (there was a spread).
    Array,
}

/// An assignment target, after lvalue conversion removed the load.
#[derive(Clone, Copy, Debug)]
pub(super) enum LValue {
    Name {
        r: u32,
        pos: u32,
    },
    /// The object is on the stack.
    Field {
        atom: Atom,
        pos: u32,
    },
    /// The object and key are on the stack.
    Elem {
        pos: u32,
    },
    /// The object and the private symbol are on the stack.
    Private {
        pos: u32,
    },
    /// `this` and the super base are on the stack.
    SuperField {
        atom: Atom,
        pos: u32,
    },
    /// `this`, the super base and the key are on the stack.
    SuperElem {
        pos: u32,
    },
}

impl LValue {
    /// Values the target keeps on the stack until its store.
    pub fn refs(self) -> u8 {
        match self {
            LValue::Name { .. } => 0,
            LValue::Field { .. } => 1,
            LValue::Elem { .. } | LValue::Private { .. } | LValue::SuperField { .. } => 2,
            LValue::SuperElem { .. } => 3,
        }
    }
}

#[derive(Clone, Copy)]
enum BinOp {
    Nullish,
    Or,
    And,
    Pow,
    In,
    Simple(fn(&mut CodeBuf<Phase1>)),
}

/// `??` / `||` `&&` seen in an unparenthesized chain (they cannot be mixed).
const MIX_NULLISH: u8 = 1;
const MIX_ANDOR: u8 = 2;

fn binop(kind: TokenKind) -> Option<(u8, BinOp)> {
    use BinOp::Simple as S;
    use TokenKind::*;
    type B = CodeBuf<Phase1>;
    Some(match kind {
        QuestionQuestion => (1, BinOp::Nullish),
        PipePipe => (2, BinOp::Or),
        AmpAmp => (3, BinOp::And),
        Pipe => (4, S(B::bor)),
        Caret => (5, S(B::bxor)),
        Amp => (6, S(B::band)),
        Eq => (7, S(B::eq)),
        Ne => (7, S(B::ne)),
        StrictEq => (7, S(B::strict_eq)),
        StrictNe => (7, S(B::strict_ne)),
        Lt => (8, S(B::lt)),
        Gt => (8, S(B::gt)),
        Le => (8, S(B::le)),
        Ge => (8, S(B::ge)),
        Instanceof => (8, S(B::instanceof)),
        In => (8, BinOp::In),
        Shl => (9, S(B::shl)),
        Shr => (9, S(B::sar)),
        UShr => (9, S(B::shr)),
        Plus => (10, S(B::add)),
        Minus => (10, S(B::sub)),
        Star => (11, S(B::mul)),
        Slash => (11, S(B::div)),
        Percent => (11, S(B::mod_)),
        StarStar => (12, BinOp::Pow),
        _ => return None,
    })
}

/// The binary operator of a compound assignment.
fn compound_op(kind: TokenKind) -> Option<fn(&mut CodeBuf<Phase1>)> {
    use TokenKind::*;
    type B = CodeBuf<Phase1>;
    Some(match kind {
        PlusAssign => B::add,
        MinusAssign => B::sub,
        StarAssign => B::mul,
        SlashAssign => B::div,
        PercentAssign => B::mod_,
        StarStarAssign => B::pow,
        ShlAssign => B::shl,
        ShrAssign => B::sar,
        UShrAssign => B::shr,
        AmpAssign => B::band,
        PipeAssign => B::bor,
        CaretAssign => B::bxor,
        _ => return None,
    })
}

impl Parser<'_, '_> {
    /// Expression: comma lists.
    pub(super) fn parse_expr(&mut self, no_in: bool) -> PResult<Expr> {
        let mut e = self.parse_assign(no_in)?;
        if self.is(TokenKind::Comma) {
            while self.is(TokenKind::Comma) {
                self.next()?;
                self.code().drop();
                self.parse_assign(no_in)?;
            }
            e = Expr::Value;
        }
        Ok(e)
    }

    /// AssignmentExpression.
    pub(super) fn parse_assign(&mut self, no_in: bool) -> PResult<Expr> {
        self.enter()?;
        let r = self.parse_assign_inner(no_in);
        self.leave();
        r
    }

    fn parse_assign_inner(&mut self, no_in: bool) -> PResult<Expr> {
        let after_q = core::mem::take(&mut self.after_q);
        if self.f.is_generator && self.tok.kw == Kw::Yield && !self.tok.has_escape() {
            return self.parse_yield(no_in);
        }
        if let Some(arrow) = self.try_arrow(no_in, after_q)? {
            return Ok(arrow);
        }
        if self.starts_assignment_pattern(Follow::Assign) {
            // `[a, b] = [b, a]`: the right side runs first; its value is the result.
            self.deferred_pattern(Binding::Assign, |p| {
                p.next()?;
                p.parse_assign(no_in)?;
                p.code().dup();
                Ok(())
            })?;
            return Ok(Expr::Value);
        }
        // `(f) = function () {}` names nothing: the target is not an identifier.
        let parenthesized = self.is(TokenKind::LParen);
        let lhs = self.parse_conditional(no_in, after_q)?;
        let op = self.tok;
        let assigns = op.kind == TokenKind::Assign
            || compound_op(op.kind).is_some()
            || matches!(
                op.kind,
                TokenKind::AmpAmpAssign
                    | TokenKind::PipePipeAssign
                    | TokenKind::QuestionQuestionAssign
            );
        if !assigns {
            return Ok(lhs);
        }
        self.parse_assign_rest(no_in, lhs, op, parenthesized)
    }

    /// An assignment after its target `lhs`, at the operator `op`.
    fn parse_assign_rest(
        &mut self,
        no_in: bool,
        lhs: Expr,
        op: crate::lexer::Token,
        parenthesized: bool,
    ) -> PResult<Expr> {
        if op.kind == TokenKind::Assign {
            let lv = self.lvalue(lhs, "invalid assignment left-hand side")?;
            self.next()?;
            if let LValue::Name { r, .. } = lv
                && !parenthesized
            {
                // NamedEvaluation: `f = function () {}` names the function `f`.
                let name = self.f.refs[r as usize].atom;
                self.parse_named(name, |p| p.parse_assign(no_in))?;
            } else {
                self.parse_assign(no_in)?;
            }
            self.emit_store(lv, true);
            return Ok(Expr::Value);
        }
        if let Some(emit_op) = compound_op(op.kind) {
            let lv = self.lvalue(lhs, "invalid assignment left-hand side")?;
            self.emit_load(lv);
            self.next()?;
            self.parse_assign(no_in)?;
            self.mark(op.start);
            emit_op(self.code());
            self.emit_store(lv, true);
            return Ok(Expr::Value);
        }
        if matches!(
            op.kind,
            TokenKind::AmpAmpAssign | TokenKind::PipePipeAssign | TokenKind::QuestionQuestionAssign
        ) {
            // Short-circuit: the store only happens when the right side is evaluated.
            let lv = self.lvalue(lhs, "invalid assignment left-hand side")?;
            self.emit_load(lv);
            self.next()?;
            let l_keep = self.new_label();
            let l_end = self.new_label();
            self.code().dup();
            match op.kind {
                TokenKind::AmpAmpAssign => self.code().jump_if_false(l_keep),
                TokenKind::PipePipeAssign => self.code().jump_if_true(l_keep),
                _ => {
                    self.code().is_nullish();
                    self.code().jump_if_false(l_keep);
                }
            }
            self.code().drop();
            if let LValue::Name { r, .. } = lv
                && !parenthesized
            {
                // NamedEvaluation, as for `=`.
                let name = self.f.refs[r as usize].atom;
                self.parse_named(name, |p| p.parse_assign(no_in))?;
            } else {
                self.parse_assign(no_in)?;
            }
            self.emit_store(lv, true);
            self.code().jump(l_end);
            self.place(l_keep);
            // Keep the current value; drop the references under it.
            for _ in 0..lv.refs() {
                self.code().nip();
            }
            self.place(l_end);
            return Ok(Expr::Value);
        }
        Ok(lhs)
    }

    /// Arrow functions start here (docs/compiler.md 3.1). Returns the arrow if there
    /// is one; async arrows and functions are rejected with a clear message.
    fn try_arrow(&mut self, no_in: bool, after_q: bool) -> PResult<Option<Expr>> {
        let tok = self.tok;
        let hint = match self.name_hint {
            Some((a, p)) if p == tok.start => a,
            _ => Atom::NULL,
        };
        match tok.kind {
            // In async functions `await` is an operator, never an arrow parameter.
            // The parameters of an arrow in an async function cannot await (the arrow
            // itself is not async; qjs's message).
            TokenKind::Ident
                if tok.is_contextual(Kw::Await)
                    && !self.f.is_async
                    && self.f.in_params
                    && self.f.kind == FuncKind::Arrow
                    && self.stack.last().is_some_and(|s| s.f.is_async) =>
            {
                return syntax(tok.start, "unexpected 'await' keyword");
            }
            TokenKind::Ident if tok.is_contextual(Kw::Await) && self.await_operator() => {}
            TokenKind::Ident => {
                let next = self.peek();
                if next.kind == TokenKind::Arrow && !next.newline_before() {
                    self.name_hint = None;
                    return self.parse_arrow(no_in, hint, after_q).map(Some);
                }
                if tok.is_contextual(Kw::Async) && !next.newline_before() {
                    let arrow = match next.kind {
                        // `async x => ...`
                        TokenKind::Ident if next.is_contextual(Kw::Await) => {
                            return syntax(next.start, "expecting '('");
                        }
                        TokenKind::Ident => true,
                        TokenKind::LParen => {
                            let mut lx = self.lx;
                            matches!(lx.next_token(), Ok(open) if super::scan::is_arrow_head(lx, open))
                                || (self.ts
                                    && self.ts_lookahead(|p| {
                                        p.next()?;
                                        Ok(p.ts_is_arrow_paren(false))
                                    }))
                        }
                        // `async <T>(x: T) => x`
                        TokenKind::Lt if self.ts => self.ts_lookahead(|p| {
                            p.next()?;
                            Ok(p.ts_is_generic_arrow())
                        }),
                        _ => false,
                    };
                    if arrow {
                        self.name_hint = None;
                        return self.parse_arrow(no_in, hint, after_q).map(Some);
                    }
                }
            }
            TokenKind::LParen
                if super::scan::is_arrow_head(self.lx, tok)
                    || (self.ts && self.ts_is_arrow_paren(after_q)) =>
            {
                self.name_hint = None;
                return self.parse_arrow(no_in, hint, after_q).map(Some);
            }
            // A generic arrow `<T>(x: T) => x`.
            TokenKind::Lt if self.ts && self.ts_is_generic_arrow() => {
                self.name_hint = None;
                return self.parse_arrow(no_in, hint, after_q).map(Some);
            }
            _ => {}
        }
        Ok(None)
    }

    /// Lvalue conversion: removes the load that `e` ended with.
    pub(super) fn lvalue(&mut self, e: Expr, msg: &'static str) -> PResult<LValue> {
        let pos = self.tok.start;
        let lv = match e {
            Expr::Name { r, pos, restricted } => {
                if restricted {
                    return syntax(pos, "invalid lvalue in strict mode");
                }
                LValue::Name { r, pos }
            }
            Expr::Field { atom, pos } => LValue::Field { atom, pos },
            Expr::Elem { pos } => LValue::Elem { pos },
            Expr::Private { pos } => LValue::Private { pos },
            Expr::SuperField { atom, pos } => LValue::SuperField { atom, pos },
            Expr::SuperElem { pos } => LValue::SuperElem { pos },
            _ => return syntax(pos, msg),
        };
        self.truncate_last();
        Ok(lv)
    }

    /// Loads the current value of a target for a compound operation, keeping the target
    /// on the stack under it.
    fn emit_load(&mut self, lv: LValue) {
        match lv {
            LValue::Name { r, pos } => {
                self.mark(pos);
                self.code().name_get(r);
            }
            LValue::Field { atom, pos } => {
                self.code().dup();
                self.mark(pos);
                self.code().get_field(atom, 0);
            }
            LValue::Elem { pos } => {
                self.mark(pos);
                self.code().get_elem2();
            }
            LValue::Private { pos } => {
                self.code().dup2();
                self.mark(pos);
                self.code().get_private_field();
            }
            LValue::SuperField { atom, pos } => {
                self.code().dup2();
                self.mark(pos);
                self.code().get_super_field(atom);
            }
            LValue::SuperElem { pos } => {
                for _ in 0..3 {
                    self.code().pick(2);
                }
                self.mark(pos);
                self.code().get_super_elem();
            }
        }
    }

    /// Before a stored value that stays on the stack: a copy under the references.
    fn emit_keep(&mut self, lv: LValue) {
        match lv.refs() {
            0 => self.code().dup(),
            1 => self.code().insert2(),
            2 => self.code().insert3(),
            _ => self.code().insert4(),
        }
    }

    /// Stores the value on top of the stack into the target. With `keep`, the value
    /// stays on the stack.
    pub(super) fn emit_store(&mut self, lv: LValue, keep: bool) {
        match lv {
            LValue::Name { r, pos } => {
                self.mark(pos);
                if keep {
                    self.code().name_set(r);
                } else {
                    self.code().name_put(r);
                }
            }
            LValue::Field { atom, pos } => {
                if keep {
                    self.code().insert2();
                }
                self.mark(pos);
                self.code().put_field(atom, 0);
            }
            LValue::Elem { pos } => {
                if keep {
                    self.code().insert3();
                }
                self.mark(pos);
                self.code().put_elem();
            }
            LValue::Private { pos } => {
                if keep {
                    self.code().insert3();
                }
                self.mark(pos);
                self.code().put_private_field();
            }
            LValue::SuperField { atom, pos } => {
                if keep {
                    self.code().insert3();
                }
                self.mark(pos);
                self.code().put_super_field(atom);
            }
            LValue::SuperElem { pos } => {
                if keep {
                    self.code().insert4();
                }
                self.mark(pos);
                self.code().put_super_elem();
            }
        }
    }

    /// `after_q`: the expression is itself the `b` of an enclosing `a ? b : c`, which the
    /// `c` here inherits (tsc's `allowReturnTypeInArrowFunction`, compiler/ts.rs).
    fn parse_conditional(&mut self, no_in: bool, after_q: bool) -> PResult<Expr> {
        let (e, _) = self.parse_binary(1, no_in)?;
        if !self.is(TokenKind::Question) {
            return Ok(e);
        }
        self.next()?;
        let l_else = self.new_label();
        let l_end = self.new_label();
        self.code().jump_if_false(l_else);
        self.after_q = self.ts;
        self.parse_assign(false)?;
        self.expect(TokenKind::Colon, ":")?;
        self.code().jump(l_end);
        self.place(l_else);
        self.after_q = after_q;
        self.parse_assign(no_in)?;
        self.place(l_end);
        Ok(Expr::Value)
    }

    /// Precedence climbing over the binary operators (docs/compiler.md 2.3). Returns
    /// the expression and which logical operators its unparenthesized chain contains.
    fn parse_binary(&mut self, min: u8, no_in: bool) -> PResult<(Expr, u8)> {
        // Where the left operand starts: it names its slot.
        // `#x in obj`: a private name only as the left operand of a relational `in`.
        let (mut lhs, mut lhs_unary) = if self.is(TokenKind::PrivateName)
            && min <= 8
            && !no_in
            && self.peek().kind == TokenKind::In
        {
            let pos = self.tok.start;
            let r = self.private_ref(pos)?;
            self.next()?;
            self.code().name_get(r);
            (Expr::PrivateName { pos }, false)
        } else {
            self.parse_unary()?
        };
        let mut mix = 0u8;
        loop {
            self.operator_tok();
            if self.ts
                && min <= 8
                && !self.tok.newline_before()
                && (self.tok.is_contextual(Kw::As) || self.tok.is_contextual(Kw::Satisfies))
            {
                // `x as T`, `x as const`, `x satisfies T`: a relational-level postfix,
                // so higher operators apply to the result (`x as T * 2` is
                // `(x as T) * 2`). The expression stays what it was: `(x as T) = 1`
                // assigns `x`.
                // ts-blank-space blanks from the end of the expression.
                let start = self.prev_end;
                self.next()?;
                self.ts_skip_type()?;
                self.ts_erase_kind(start, self.prev_end, super::ts::ER_AS);
                self.extend_anon_fn(start);
                lhs_unary = false;
                continue;
            }
            let Some((prec, op)) = binop(self.tok.kind) else {
                break;
            };
            if prec < min || (matches!(op, BinOp::In) && no_in) {
                break;
            }
            let op_tok = self.tok;
            if matches!(op, BinOp::Pow) && lhs_unary {
                return syntax(
                    op_tok.start,
                    "unparenthesized unary expression can't appear on the left-hand side of '**'",
                );
            }
            self.next()?;
            let l_short = self.new_label();
            match op {
                BinOp::Nullish => {
                    self.code().dup();
                    self.code().is_nullish();
                    self.code().jump_if_false(l_short);
                    self.code().drop();
                }
                BinOp::Or => {
                    self.code().dup();
                    self.code().jump_if_true(l_short);
                    self.code().drop();
                }
                BinOp::And => {
                    self.code().dup();
                    self.code().jump_if_false(l_short);
                    self.code().drop();
                }
                _ => {}
            }
            // `**` is right-associative.
            let next_min = if matches!(op, BinOp::Pow) {
                prec
            } else {
                prec + 1
            };
            let (_, rmix) = self.parse_binary(next_min, no_in)?;
            let this = match op {
                BinOp::Nullish => MIX_NULLISH,
                BinOp::Or | BinOp::And => MIX_ANDOR,
                _ => 0,
            };
            let all = mix | rmix;
            if (this == MIX_NULLISH && all & MIX_ANDOR != 0)
                || (this == MIX_ANDOR && all & MIX_NULLISH != 0)
            {
                return syntax(op_tok.start, "cannot mix ?? with && or ||");
            }
            mix = all | this;
            match op {
                BinOp::Nullish | BinOp::Or | BinOp::And => self.place(l_short),
                BinOp::Pow => {
                    self.mark(op_tok.start);
                    self.code().pow();
                }
                BinOp::In => {
                    self.mark(op_tok.start);
                    if matches!(lhs, Expr::PrivateName { .. }) {
                        self.code().private_in();
                    } else {
                        self.code().in_();
                    }
                }
                BinOp::Simple(emit) => {
                    self.mark(op_tok.start);
                    emit(self.code());
                }
            }
            lhs = Expr::Value;
            lhs_unary = false;
        }
        Ok((lhs, mix))
    }

    /// UnaryExpression. Returns the expression and whether it was a unary operator
    /// (for the `**` rule).
    fn parse_unary(&mut self) -> PResult<(Expr, bool)> {
        self.enter()?;
        let r = self.parse_unary_inner();
        self.leave();
        r
    }

    fn parse_unary_inner(&mut self) -> PResult<(Expr, bool)> {
        let tok = self.tok;
        // Set by `delete` for its operand: an optional chain ends in a delete.
        let delete_operand = core::mem::take(&mut self.delete_operand);
        match tok.kind {
            TokenKind::Delete => {
                self.next()?;
                self.delete_operand = true;
                let (e, _) = self.parse_unary()?;
                self.delete_operand = false;
                match e {
                    Expr::Name { .. } => {
                        return syntax(
                            tok.start,
                            "cannot delete a direct reference in strict mode",
                        );
                    }
                    Expr::Field { atom, pos } => {
                        self.truncate_last();
                        self.code().push_atom(atom);
                        self.mark(pos);
                        self.code().delete();
                    }
                    Expr::Elem { pos } => {
                        self.truncate_last();
                        self.mark(pos);
                        self.code().delete();
                    }
                    Expr::Private { .. } => {
                        return syntax(self.tok.start, "cannot delete a private class field");
                    }
                    Expr::SuperField { pos, .. } | Expr::SuperElem { pos } => {
                        // The references are evaluated, then it is a ReferenceError.
                        self.truncate_last();
                        let n = if matches!(e, Expr::SuperField { .. }) {
                            2
                        } else {
                            3
                        };
                        for _ in 0..n {
                            self.code().drop();
                        }
                        let msg = self.heap.atom_str("unsupported reference to 'super'")?;
                        self.mark(pos);
                        self.code().throw_error(msg, 1);
                        self.code().push_true();
                    }
                    // `delete a?.b`: the chain did the delete.
                    Expr::Deleted => {}
                    _ => {
                        self.code().drop();
                        self.code().push_true();
                    }
                }
            }
            TokenKind::Void => {
                self.next()?;
                self.parse_unary()?;
                self.code().drop();
                self.code().undefined();
            }
            TokenKind::Typeof => {
                self.next()?;
                let (e, _) = self.parse_unary()?;
                if let Expr::Name { r, pos, .. } = e {
                    self.truncate_last();
                    self.mark(pos);
                    self.code().name_typeof(r);
                }
                self.code().typeof_();
            }
            TokenKind::Plus | TokenKind::Minus | TokenKind::Tilde | TokenKind::Bang => {
                self.next()?;
                self.parse_unary()?;
                self.mark(tok.start);
                match tok.kind {
                    TokenKind::Plus => self.code().plus(),
                    TokenKind::Minus => self.code().neg(),
                    TokenKind::Tilde => self.code().bnot(),
                    _ => self.code().not(),
                }
            }
            TokenKind::PlusPlus | TokenKind::MinusMinus => {
                self.next()?;
                let (e, _) = self.parse_unary()?;
                let lv = self.lvalue(e, "invalid increment/decrement operand")?;
                self.emit_load(lv);
                self.mark(tok.start);
                if tok.kind == TokenKind::PlusPlus {
                    self.code().inc();
                } else {
                    self.code().dec();
                }
                self.emit_store(lv, true);
                // An UpdateExpression, not a UnaryExpression: `++a ** 2` is valid.
                return Ok((Expr::Value, false));
            }
            // The parameters of an arrow in an async function cannot await (the arrow
            // itself is not async; qjs's message).
            TokenKind::Ident
                if tok.is_contextual(Kw::Await)
                    && !self.f.is_async
                    && self.f.in_params
                    && self.f.kind == FuncKind::Arrow
                    && self.stack.last().is_some_and(|s| s.f.is_async) =>
            {
                return syntax(tok.start, "unexpected 'await' keyword");
            }
            TokenKind::Ident if tok.is_contextual(Kw::Await) && self.await_operator() => {
                if self.f.in_params {
                    return syntax(tok.start, "await in default expression");
                }
                self.next()?;
                self.parse_unary()?;
                self.mark(tok.start);
                self.code().await_(0);
            }
            // A type assertion `<T>x` (TypeScript): the operand stays what it was, so
            // `(<T>x)++` updates `x`.
            TokenKind::Lt if self.ts => {
                self.next()?;
                self.ts_skip_type()?;
                if !self.is(TokenKind::Gt) {
                    return self.ts_error();
                }
                self.next()?;
                self.ts_erase(tok.start);
                // NamedEvaluation sees through the assertion, as through parentheses.
                let operand = self.tok.start;
                if let Some((a, p)) = self.name_hint
                    && p == tok.start
                {
                    self.name_hint = Some((a, operand));
                }
                let (e, _) = self.parse_unary()?;
                if self.last_anon_fn == Some((operand, self.prev_end)) {
                    self.last_anon_fn = Some((tok.start, self.prev_end));
                }
                return Ok((e, true));
            }
            _ => return Ok((self.parse_postfix(delete_operand)?, false)),
        }
        Ok((Expr::Value, true))
    }

    fn parse_postfix(&mut self, delete_operand: bool) -> PResult<Expr> {
        let e = self.parse_lhs(delete_operand)?;
        let tok = self.tok;
        if !matches!(tok.kind, TokenKind::PlusPlus | TokenKind::MinusMinus) || tok.newline_before()
        {
            return Ok(e);
        }
        let lv = self.lvalue(e, "invalid increment/decrement operand")?;
        self.next()?;
        // Leaves the old (numeric) value: `x++` is `old = +x; x = old + 1; old`.
        self.emit_load(lv);
        self.code().to_numeric();
        self.emit_keep(lv);
        self.mark(tok.start);
        if tok.kind == TokenKind::PlusPlus {
            self.code().inc();
        } else {
            self.code().dec();
        }
        self.emit_store(lv, false);
        Ok(Expr::Value)
    }

    /// LeftHandSideExpression: `new`, member access, calls, optional chains.
    pub(super) fn parse_lhs(&mut self, delete_operand: bool) -> PResult<Expr> {
        // The whole content of parentheses (`(a?.b)()` keeps the reference).
        let whole = self.paren_inner == self.tok.start;
        // Where the chain starts: it names the slots of its calls and indexing.
        let mut e = if self.is(TokenKind::New) {
            self.parse_new()?
        } else {
            self.parse_primary()?
        };
        // Short-circuit pads of an optional chain, indexed by stack depth - 1.
        let mut pads: [Option<Label>; 2] = [None, None];
        loop {
            let tok = self.tok;
            // Where the chain so far ends (D2850).
            match tok.kind {
                TokenKind::Dot => {
                    self.next()?;
                    e = self.parse_dot_name(tok.start)?;
                }
                TokenKind::LBracket => {
                    self.next()?;
                    e = self.parse_index(tok.start)?;
                }
                TokenKind::LParen => {
                    // qjs compiles a call of the name `eval` to its own opcode, never
                    // a tail call.
                    let eval = matches!(e, Expr::Name { r, restricted: true, .. }
                        if self.heap.atom_name(self.f.refs[r as usize].atom) == "eval");
                    self.prepare_call(e);
                    let args = self.parse_args()?;
                    self.mark(tok.start);
                    if matches!(args, Args::Count(_)) && !eval {
                        self.f.tail_call = Some(self.f.code.pos());
                    }
                    self.emit_call(args);
                    e = Expr::Value;
                }
                TokenKind::QuestionDot => {
                    self.next()?;
                    match self.tok.kind {
                        TokenKind::LParen => {
                            // `f?.()` / `o.m?.()`: test the callee, keep `this`.
                            self.prepare_call(e);
                            let pad = *pads[1].get_or_insert_with(|| self.f.code.new_label());
                            self.code().swap();
                            self.code().dup();
                            self.code().is_nullish();
                            self.code().jump_if_true(pad);
                            self.code().swap();
                            let paren = self.tok.start;
                            let args = self.parse_args()?;
                            self.mark(paren);
                            self.emit_call(args);
                            e = Expr::Value;
                        }
                        _ => {
                            let pad = *pads[0].get_or_insert_with(|| self.f.code.new_label());
                            self.code().dup();
                            self.code().is_nullish();
                            self.code().jump_if_true(pad);
                            if self.is(TokenKind::LBracket) {
                                let pos = self.tok.start;
                                self.next()?;
                                e = self.parse_index(pos)?;
                            } else {
                                e = self.parse_dot_name(tok.start)?;
                            }
                        }
                    }
                }
                // A non-null assertion `x!` (TypeScript).
                TokenKind::Bang if self.ts && !tok.newline_before() => {
                    let end = self.prev_end;
                    self.next()?;
                    self.ts_erase(tok.start);
                    self.extend_anon_fn(end);
                }
                // Type arguments: `f<T>(x)`, `` f<T>`t` ``, `f<T>` (or a comparison).
                k if self.ts && super::ts::is_lt(k) => {
                    if !self.ts_type_args_in_expr() {
                        break;
                    }
                }
                TokenKind::NoSubstTemplate | TokenKind::TemplateHead => {
                    if pads.iter().any(|p| p.is_some()) {
                        return syntax(
                            tok.start,
                            "template literal cannot appear in an optional chain",
                        );
                    }
                    self.prepare_call(e);
                    let argc = self.parse_tagged_template()?;
                    self.mark(tok.start);
                    self.f.tail_call = Some(self.f.code.pos());
                    self.code().call(argc);
                    e = Expr::Value;
                }
                _ => break,
            }
        }
        if pads.iter().any(|p| p.is_some()) {
            // `(a?.b)()` and `(a?.b)?.()` call with `this` = `a`.
            let callee = whole && !delete_operand && self.is(TokenKind::RParen) && {
                let (t1, t2) = self.peek2();
                t1.kind == TokenKind::LParen
                    || (t1.kind == TokenKind::QuestionDot && t2.kind == TokenKind::LParen)
            };
            if callee {
                self.prepare_call(e);
                // The call follows the parentheses, past the chain's pads.
            }
            if delete_operand {
                // `delete a?.b.c`: delete the chain's last reference.
                match e {
                    Expr::Field { atom, pos } => {
                        self.truncate_last();
                        self.code().push_atom(atom);
                        self.mark(pos);
                        self.code().delete();
                    }
                    Expr::Elem { pos } => {
                        self.truncate_last();
                        self.mark(pos);
                        self.code().delete();
                    }
                    Expr::Private { .. } => {
                        return syntax(self.tok.start, "cannot delete a private class field");
                    }
                    _ => {
                        self.code().drop();
                        self.code().push_true();
                    }
                }
            }
            // Short-circuited: drop what the chain had pushed and produce `undefined`
            // (`true` for a delete).
            let l_end = self.new_label();
            self.code().jump(l_end);
            if let Some(p2) = pads[1] {
                self.place(p2);
                self.code().drop();
            }
            let p1 = pads[0].unwrap_or_else(|| self.f.code.new_label());
            self.place(p1);
            self.code().drop();
            if delete_operand {
                self.code().push_true();
            } else {
                self.code().undefined();
                if callee {
                    self.code().undefined();
                }
            }
            self.place(l_end);
            return Ok(if delete_operand {
                Expr::Deleted
            } else if callee {
                Expr::Callee
            } else {
                Expr::OptChain
            });
        }
        Ok(e)
    }

    /// Before the arguments of a call: the callee and `this` on the stack.
    pub(super) fn prepare_call(&mut self, e: Expr) {
        match e {
            Expr::Field { atom, pos } => {
                self.truncate_last();
                self.mark(pos);
                self.code().get_method(atom, 0);
            }
            Expr::Elem { pos } => {
                self.truncate_last();
                self.mark(pos);
                self.code().get_elem_method();
            }
            Expr::Private { pos } => {
                // `obj sym` -> `f obj`.
                self.truncate_last();
                self.code().pick(1);
                self.code().rot3r();
                self.mark(pos);
                self.code().get_private_field();
                self.code().swap();
            }
            // `super.m()` calls with `this` (read again: nothing can change it).
            Expr::SuperField { pos, .. } | Expr::SuperElem { pos } => {
                self.emit_this(pos);
            }
            // `(a?.b)()`: the chain left both.
            Expr::Callee => {}
            _ => self.code().undefined(),
        }
    }

    /// The property name after `.` (or `?.`).
    pub(super) fn parse_dot_name(&mut self, pos: u32) -> PResult<Expr> {
        if self.is(TokenKind::PrivateName) {
            let tok = self.tok;
            let r = self.private_ref(tok.start)?;
            self.next()?;
            self.code().name_get(r);
            self.mark(pos);
            self.code().get_private_field();
            return Ok(Expr::Private { pos });
        }
        if !self.tok.kind.is_identifier_name() {
            return syntax(self.tok.start, "expecting field name");
        }
        let atom = self.ident_atom()?;
        self.next()?;
        self.mark(pos);
        self.code().get_field(atom, 0);
        Ok(Expr::Field { atom, pos })
    }

    /// `[expr]` after the `[`. A string literal key becomes a `get_field`. `at`, where
    /// the object starts, names its slot.
    fn parse_index(&mut self, pos: u32) -> PResult<Expr> {
        let key = self.parse_expr(false)?;
        self.expect(TokenKind::RBracket, "]")?;
        if let Expr::Str { idx } = key {
            let s = self.f.consts[idx as usize].as_string();
            if let Some(s) = s {
                self.truncate_last();
                let atom = self.heap.intern(s)?;
                self.mark(pos);
                self.code().get_field(atom, 0);
                return Ok(Expr::Field { atom, pos });
            }
        }
        self.mark(pos);
        self.code().get_elem();
        Ok(Expr::Elem { pos })
    }

    /// A TypeScript assertion after an expression ending at `end` (`x as T`, `x!`): an
    /// anonymous function that was the whole expression still is (tsc erases the
    /// assertion, so NamedEvaluation names it).
    fn extend_anon_fn(&mut self, end: u32) {
        if let Some((s, e)) = self.last_anon_fn
            && e == end
        {
            self.last_anon_fn = Some((s, self.prev_end));
        }
    }

    /// `( args )`: the arguments are pushed one by one, or, from the first spread
    /// on, collected into an array (`f(a, ...b)` -> `array_from 1; array_spread`).
    pub(super) fn parse_args(&mut self) -> PResult<Args> {
        self.expect(TokenKind::LParen, "(")?;
        let mut argc: u32 = 0;
        let mut array = false;
        while !self.is(TokenKind::RParen) {
            if self.is(TokenKind::Ellipsis) {
                if !array {
                    self.code().array_from(argc as u16);
                    array = true;
                }
                self.next()?;
                self.parse_assign(false)?;
                self.code().array_spread();
            } else {
                self.parse_assign(false)?;
                if array {
                    self.code().array_push();
                } else {
                    argc += 1;
                    if argc > u16::MAX as u32 {
                        return syntax(self.tok.start, "Too many call arguments");
                    }
                }
            }
            if !self.eat(TokenKind::Comma)? {
                break;
            }
        }
        self.expect(TokenKind::RParen, ")")?;
        Ok(if array {
            Args::Array
        } else {
            Args::Count(argc as u16)
        })
    }

    /// The call after `prepare_call`.
    pub(super) fn emit_call(&mut self, args: Args) {
        match args {
            Args::Count(n) => self.code().call(n),
            Args::Array => self.code().call_spread(),
        }
    }

    /// `new X(args)` / `new X`.
    fn parse_new(&mut self) -> PResult<Expr> {
        let pos = self.tok.start;
        self.next()?;
        if self.is(TokenKind::Dot) {
            self.next()?;
            if !self.tok.is_contextual(Kw::Target) {
                return syntax(self.tok.start, "expecting target");
            }
            self.next()?;
            let Some(r) = self.new_target_ref(pos) else {
                return syntax(pos, "new.target only allowed within functions");
            };
            self.code().name_get(r);
            return Ok(Expr::Value);
        }
        if self.is(TokenKind::Import) && self.peek().kind == TokenKind::LParen {
            return syntax(self.tok.start, "invalid use of 'import()'");
        }
        self.enter()?;
        let mut e = if self.is(TokenKind::New) {
            self.parse_new()?
        } else {
            self.parse_primary()?
        };
        self.leave();
        // MemberExpression: no calls before the arguments of `new`.
        loop {
            let tok = self.tok;
            match tok.kind {
                TokenKind::Dot => {
                    self.next()?;
                    e = self.parse_dot_name(tok.start)?;
                }
                TokenKind::LBracket => {
                    self.next()?;
                    e = self.parse_index(tok.start)?;
                }
                TokenKind::QuestionDot => {
                    return syntax(
                        tok.start,
                        "new keyword cannot be used with an optional chain",
                    );
                }
                k if self.ts && super::ts::is_lt(k) => {
                    if !self.ts_type_args_in_expr() {
                        break;
                    }
                }
                TokenKind::NoSubstTemplate | TokenKind::TemplateHead => {
                    // `new tag`x`` constructs the result of the tagged call.
                    self.prepare_call(e);
                    let argc = self.parse_tagged_template()?;
                    self.mark(tok.start);
                    self.code().call(argc);
                    e = Expr::Value;
                }
                _ => break,
            }
        }
        // The position of `new` is the token after the constructor: its `(`, or what
        // follows `new X` (as in qjs).
        let at = self.tok.start;
        let args = if self.is(TokenKind::LParen) {
            self.parse_args()?
        } else {
            Args::Count(0)
        };
        self.mark(at);
        match args {
            Args::Count(n) => self.code().construct(n),
            Args::Array => self.code().construct_spread(),
        }
        Ok(Expr::Value)
    }

    /// A regular expression literal (0033): the pattern is compiled here, for its early
    /// errors (qjs reports them at the literal) and once for all evaluations, each of
    /// which creates a fresh RegExp: `program pattern flags; call_intrinsic %RegExpCreate
    /// 3`.
    #[inline(never)]
    fn parse_regex_literal(&mut self) -> PResult<Expr> {
        let tok = self.lx.rescan_as_regex(self.tok)?;
        let text = self.lx.text(&tok);
        let close = text.iter().rposition(|&b| b == b'/').unwrap_or(0);
        let utf16 = |b: &[u8]| -> alloc::vec::Vec<u16> {
            core::str::from_utf8(b)
                .unwrap_or("\u{FFFD}")
                .encode_utf16()
                .collect()
        };
        let pattern = utf16(&text[1..close.max(1)]);
        let flags = utf16(&text[close + 1..]);
        let deep = self.max_depth == super::parser::MAX_DEPTH;
        let program = match crate::builtins::regexp::compile(self.heap, &pattern, &flags, deep) {
            Ok(program) => program,
            Err(e) if e.need_stack() => return Err(self.need_stack()),
            // Only where the host cannot hand the tables over: elsewhere the compile
            // stopped before it began (`compiler::needs_props`, D3350).
            Err(e) if e.need_tables() => {
                let msg = crate::builtins::regexp::NO_PROPS;
                return syntax(tok.start, alloc::string::String::from(msg));
            }
            Err(e) => return syntax(tok.start, alloc::string::String::from(e.message())),
        };
        // The program is compiled once per literal and shared by the RegExp objects of
        // every evaluation (D1502); its cell sits in the constant pool.
        let cell = crate::builtins::regexp::program_cell(self.heap, &program)?;
        let prog = self.add_const(crate::value::Value::internal(cell));
        self.tok = tok;
        let p = self.string_const(&pattern)?;
        let f = self.string_const(&flags)?;
        self.next()?;
        self.code().push_const(prog);
        self.code().push_const(p);
        self.code().push_const(f);
        let create = const { crate::bytecode::intrinsics::const_id("RegExpCreate") };
        self.code().call_intrinsic(create, 3);
        Ok(Expr::Value)
    }

    pub(super) fn parse_primary(&mut self) -> PResult<Expr> {
        self.enter()?;
        let r = self.parse_primary_inner();
        self.leave();
        r
    }

    fn parse_primary_inner(&mut self) -> PResult<Expr> {
        let tok = self.tok;
        match tok.kind {
            TokenKind::Number => {
                let lit = self.lx.number_literal(&tok);
                let n = crate::num::literal_digits_value(lit.base.radix(), lit.digits);
                self.next()?;
                self.emit_number(n);
                Ok(Expr::Value)
            }
            TokenKind::BigInt => {
                self.emit_bigint_literal()?;
                self.next()?;
                Ok(Expr::Value)
            }
            TokenKind::String => {
                let idx = self.cooked_string_const()?;
                self.next()?;
                self.code().push_const(idx);
                Ok(Expr::Str { idx })
            }
            TokenKind::NoSubstTemplate | TokenKind::TemplateHead => self.parse_template(),
            TokenKind::Slash | TokenKind::SlashAssign => self.parse_regex_literal(),
            TokenKind::Ident if self.at_async_function() => {
                let hint = self.take_name_hint(tok.start);
                self.next()?;
                self.parse_function_expression(hint, tok.start, true)
            }
            TokenKind::Ident => self.parse_ident_ref(),
            TokenKind::This => {
                self.next()?;
                self.emit_this(tok.start);
                Ok(Expr::Value)
            }
            TokenKind::Null => {
                self.next()?;
                self.code().null();
                Ok(Expr::Value)
            }
            TokenKind::True => {
                self.next()?;
                self.code().push_true();
                Ok(Expr::Value)
            }
            TokenKind::False => {
                self.next()?;
                self.code().push_false();
                Ok(Expr::Value)
            }
            TokenKind::LParen => {
                self.next()?;
                if self.is(TokenKind::RParen) {
                    return self.unexpected();
                }
                // NamedEvaluation sees through parentheses: `x = (function () {})`.
                if let Some((a, p)) = self.name_hint
                    && p == tok.start
                {
                    self.name_hint = Some((a, self.tok.start));
                }
                let inner = self.tok.start;
                let outer = core::mem::replace(&mut self.paren_inner, inner);
                let e = self.parse_expr(false);
                self.paren_inner = outer;
                let e = e?;
                self.expect(TokenKind::RParen, ")")?;
                // A parenthesized anonymous function is still one (computed keys name
                // it at run time).
                if self
                    .last_anon_fn
                    .is_some_and(|(s, e)| s == inner && e + 1 == self.prev_end)
                {
                    self.last_anon_fn = Some((tok.start, self.prev_end));
                }
                // Parentheses keep references (`(a.b)()`, `(x) = 1`) but not
                // literals as patterns (`({a}) = 1` is an error).
                Ok(match e {
                    Expr::ObjectLit | Expr::ArrayLit | Expr::Str { .. } => Expr::Value,
                    e => e,
                })
            }
            TokenKind::LBracket => self.parse_array(),
            TokenKind::LBrace => self.parse_object(),
            TokenKind::Function => {
                let hint = self.take_name_hint(tok.start);
                self.parse_function_expression(hint, tok.start, false)
            }
            TokenKind::Class => {
                let hint = self.take_name_hint(tok.start);
                self.parse_class(false, hint)?;
                Ok(Expr::Value)
            }
            TokenKind::At => {
                let hint = self.take_name_hint(tok.start);
                self.parse_class_decorators()?;
                self.expect_decorated_class(false)?;
                self.parse_class(false, hint)?;
                Ok(Expr::Value)
            }
            TokenKind::Super => self.parse_super(),
            // strip-types parses modules: `import(...)` and `import.meta` compile to
            // placeholders there.
            TokenKind::Import if self.stripping() => {
                self.next()?;
                if self.eat(TokenKind::Dot)? {
                    // `import.meta`, `import.defer(...)`
                    self.next()?;
                    self.code().undefined();
                    if self.is(TokenKind::LParen) {
                        self.code().undefined();
                        let args = self.parse_args()?;
                        self.emit_call(args);
                    }
                } else {
                    self.code().undefined();
                    self.prepare_call(Expr::Value);
                    let args = self.parse_args()?;
                    self.emit_call(args);
                }
                Ok(Expr::Value)
            }
            TokenKind::Import => self.parse_import_call(),
            TokenKind::Percent if self.opts.privileged => self.parse_intrinsic_call(),
            _ => self.unexpected(),
        }
    }

    /// `import(specifier [, options])` (ImportCall, with import attributes): the call
    /// returns a promise that djs always rejects, having no module loader
    /// (builtins/import.ts). `import.meta` is module code only.
    fn parse_import_call(&mut self) -> PResult<Expr> {
        let pos = self.tok.start;
        self.next()?;
        if self.eat(TokenKind::Dot)? {
            if crate::EMBED
                && self.tok.is_contextual(Kw::Meta)
                && self.module.is_some()
                && !self.tok.has_escape()
            {
                self.import_meta(pos)?;
                return Ok(Expr::Value);
            }
            if self.tok.is_contextual(Kw::Meta) {
                return syntax(self.tok.start, "import.meta only valid in module code");
            }
            return syntax(self.tok.start, "meta expected");
        }
        self.expect(TokenKind::LParen, "(")?;
        self.parse_assign(false)?;
        if self.eat(TokenKind::Comma)? && !self.is(TokenKind::RParen) {
            self.parse_assign(false)?;
            self.eat(TokenKind::Comma)?;
        } else {
            self.code().undefined();
        }
        self.expect(TokenKind::RParen, ")")?;
        self.mark(pos);
        if crate::EMBED {
            // `%ModuleOp(specifier, options, referrer, fromModule)`: the import goes to
            // the host's loader, which resolves the specifier against this unit's module
            // key or script name (builtins/module.ts ImportCall). Only a module key
            // identifies an importing module: a script can have the same name.
            let units: alloc::vec::Vec<u16> = self.opts.filename.encode_utf16().collect();
            let referrer = self.string_const(&units)?;
            self.code().push_const(referrer);
            if self.module.is_some() {
                self.code().push_true();
            } else {
                self.code().push_false();
            }
            let id = crate::bytecode::intrinsics::intrinsic_id_of!("ModuleOp");
            self.code().call_intrinsic(id, 4);
        } else {
            let id = crate::bytecode::intrinsics::intrinsic_id_of!("DynamicImport");
            self.code().call_intrinsic(id, 2);
        }
        Ok(Expr::Value)
    }

    /// `super(args)`, `super.x`, `super[k]` (docs/compiler.md 7.9).
    fn parse_super(&mut self) -> PResult<Expr> {
        let pos = self.tok.start;
        self.next()?;
        let tok = self.tok;
        let kind = self.own_this_kind();
        self.parse_super_inner(pos, tok, kind)
    }

    fn parse_super_inner(
        &mut self,
        pos: u32,
        tok: crate::lexer::Token,
        kind: Option<FuncKind>,
    ) -> PResult<Expr> {
        match tok.kind {
            TokenKind::LParen => {
                if kind != Some(FuncKind::DerivedCtor) {
                    return syntax(
                        tok.start,
                        "super() is only valid in a derived class constructor",
                    );
                }
                self.parse_super_call(pos)?;
                Ok(Expr::Value)
            }
            TokenKind::Dot | TokenKind::LBracket => {
                if !kind.is_some_and(FuncKind::is_method) {
                    return syntax(tok.start, "'super' is only valid in a method");
                }
                // MakeSuperPropertyReference: `this`, then the base from the home object,
                // then the key (converted at the access).
                self.emit_this(pos);
                self.declare_pseudo(super::func::VarKind::HomeObject);
                let home = self.atom_home;
                let r = self.name_ref(home, pos);
                self.code().name_get(r);
                self.code().get_super();
                self.next()?;
                if tok.kind == TokenKind::Dot {
                    if self.is(TokenKind::PrivateName) {
                        return syntax(self.tok.start, "private class field forbidden after super");
                    }
                    if !self.tok.kind.is_identifier_name() {
                        return syntax(self.tok.start, "expecting field name");
                    }
                    let atom = self.ident_atom()?;
                    self.next()?;
                    self.mark(tok.start);
                    self.code().get_super_field(atom);
                    Ok(Expr::SuperField {
                        atom,
                        pos: tok.start,
                    })
                } else {
                    self.parse_expr(false)?;
                    self.expect(TokenKind::RBracket, "]")?;
                    self.mark(tok.start);
                    self.code().get_super_elem();
                    Ok(Expr::SuperElem { pos: tok.start })
                }
            }
            _ => syntax(tok.start, "invalid use of 'super'"),
        }
    }

    /// `super(args)` in a derived constructor (or an arrow in one): constructs the
    /// parent with this new.target, binds `this` (once) and runs the field
    /// initializers.
    fn parse_super_call(&mut self, pos: u32) -> PResult<()> {
        use super::func::VarKind;
        if matches!(self.own_this_function(), Ok(None)) {
            return self.parse_own_super_call(pos);
        }
        self.declare_pseudo(VarKind::ActiveFunc);
        let active = self.atom_active;
        let r = self.name_ref(active, pos);
        self.code().name_get(r);
        self.code().get_super();
        let paren = self.tok.start;
        let args = self.parse_args()?;
        let Some(nt) = self.new_target_ref(pos) else {
            return Err(super::resolve::internal("super() without new.target"));
        };
        self.code().name_get(nt);
        self.mark(paren);
        match args {
            Args::Count(n) => self.code().super_call(n),
            Args::Array => self.code().super_call_spread(),
        }
        self.emit_bind_this(pos, false);
        Ok(())
    }

    /// `super(args)` in the derived constructor itself (0270): the super constructor
    /// and new.target come from the frame, not from bindings its prologue sets up.
    /// Arguments that run no code let `super_call_frame` read the super constructor
    /// after them; otherwise it is read before them (SuperCall: GetSuperConstructor,
    /// then ArgumentListEvaluation).
    fn parse_own_super_call(&mut self, pos: u32) -> PResult<()> {
        use crate::bytecode::special;
        // Straight-line code from the entry, no `super()` before (in the arguments
        // either) and no arrow that could have called one: `this` is unbound here, and
        // bound for everything compiled after this call.
        let straight = !self.f.ctor_return_used && self.f.code.label_count() == self.f.ctor_labels;
        let unbound = |f: &super::func::FuncState| !f.super_called && !f.this_escaped;
        let first = straight && unbound(&self.f);
        let start = self.f.code.pos();
        let paren = self.tok.start;
        let args = self.parse_args()?;
        let first = first && unbound(&self.f);
        self.f.super_called = true;
        match args {
            Args::Count(n) if self.runs_no_code(start) => {
                self.mark(paren);
                self.code().super_call_frame(n);
            }
            _ => {
                let mid = self.f.code.pos();
                self.code().special_object(special::ACTIVE_FUNCTION);
                self.code().get_super();
                let end = self.f.code.pos();
                self.rotate_code(start, mid, end);
                self.code().special_object(special::NEW_TARGET);
                self.mark(paren);
                match args {
                    Args::Count(n) => self.code().super_call(n),
                    Args::Array => self.code().super_call_spread(),
                }
            }
        }
        self.emit_bind_this(pos, first);
        self.f.this_bound |= first;
        Ok(())
    }

    /// Whether the code from `start` on only pushes constants, reads bindings of this
    /// function and builds literals of them: nothing that runs user code.
    fn runs_no_code(&self, start: u32) -> bool {
        use crate::bytecode::Op;
        self.f.code.insns_from(start).iter().all(|p| match p.op() {
            Op::NameGet => {
                let r = &self.f.refs[p.imm_a() as usize];
                self.f.lookup(r.scope, r.atom).is_some()
            }
            Op::Undefined
            | Op::Null
            | Op::PushTrue
            | Op::PushFalse
            | Op::PushI8
            | Op::PushI32
            | Op::PushConst
            | Op::PushAtom
            | Op::Object
            | Op::DefineField
            | Op::ArrayFrom => true,
            _ => false,
        })
    }

    /// After `super(...)` constructed `this` (on the stack, where it stays): binds it
    /// (BindThisValue: a ReferenceError if it is bound already; `unbound`: it cannot be)
    /// and runs the field initializers of the constructor's class
    /// (InitializeInstanceElements).
    pub(super) fn emit_bind_this(&mut self, pos: u32, unbound: bool) {
        self.mark(pos);
        if !unbound {
            let this = self.this_ref(pos);
            self.code().name_get(this);
            self.code().check_this_uninit();
        }
        self.code().dup();
        let this = self.this_ref(pos);
        self.code().name_put(this);
        let fields = match self.own_this_function() {
            Ok(None) => self.f.fields_atom,
            Ok(Some(i)) => self.stack[i].f.fields_atom,
            Err(()) => Atom::NULL,
        };
        self.emit_param_prop_decls(pos);
        self.emit_init_fields(fields, pos);
        self.emit_param_prop_assigns(pos);
    }

    /// `this` on the stack: calls the class's instance field initializer (its hidden
    /// binding `fields`, `undefined` without fields) with it; `this` stays.
    pub(super) fn emit_init_fields(&mut self, fields: Atom, pos: u32) {
        let r = self.name_ref(fields, pos);
        let skip = self.new_label();
        self.code().name_get(r);
        self.code().dup();
        self.code().is_undefined();
        self.code().jump_if_true(skip);
        self.code().pick(1);
        self.mark(pos);
        self.code().call(0);
        self.place(skip);
        self.code().drop();
    }

    /// `%Name(args)` in privileged code: `call_intrinsic id, argc` (D1270).
    fn parse_intrinsic_call(&mut self) -> PResult<Expr> {
        let pos = self.tok.start;
        self.next()?;
        if !self.is(TokenKind::Ident) {
            return syntax(self.tok.start, "intrinsic name expected");
        }
        let name = self.lx.text(&self.tok);
        let name = core::str::from_utf8(name).unwrap_or("");
        // Privileged code compiles only in builds that also run the prelude source, which
        // have the names (D3340).
        #[cfg(djs_intrinsic_names)]
        let id = crate::bytecode::intrinsics::intrinsic_id(name);
        #[cfg(not(djs_intrinsic_names))]
        let id: Option<u16> = None;
        let Some(id) = id else {
            return syntax(
                self.tok.start,
                crate::text::cat!("unknown intrinsic %", name),
            );
        };
        let info = crate::bytecode::intrinsics::intrinsic(id).expect("intrinsic id");
        self.next()?;
        let paren = self.tok.start;
        let argc = match self.parse_args()? {
            Args::Count(n) => n,
            Args::Array => return syntax(paren, "spread arguments in an intrinsic call"),
        };
        let ok = if info.variadic {
            argc >= u16::from(info.params)
        } else {
            argc == u16::from(info.params)
        };
        if !ok {
            return syntax(
                paren,
                crate::text::cat!("wrong number of arguments for %", name),
            );
        }
        self.mark(pos);
        self.code().call_intrinsic(id, argc);
        Ok(Expr::Value)
    }

    /// An identifier reference.
    pub(super) fn parse_ident_ref(&mut self) -> PResult<Expr> {
        let tok = self.tok;
        if tok.kw == Kw::Yield {
            return syntax(tok.start, "unexpected 'yield' keyword");
        }
        if tok.kw == Kw::Await && self.f.kind == FuncKind::StaticBlock && !tok.has_escape() {
            return syntax(tok.start, "unexpected 'await' keyword");
        }
        if tok.is_escaped_reserved()
            || tok.kw.is_strict_reserved()
            || (tok.kw == Kw::Await && self.await_reserved())
        {
            return self.unexpected();
        }
        let atom = self.ident_atom()?;
        if tok.kw == Kw::Arguments {
            self.note_arguments(tok.start)?;
        }
        self.next()?;
        let r = self.name_ref(atom, tok.start);
        self.mark(tok.start);
        self.code().name_get(r);
        Ok(Expr::Name {
            r,
            pos: tok.start,
            restricted: matches!(tok.kw, Kw::Eval | Kw::Arguments),
        })
    }

    /// An untagged template literal: the cooked parts and `to_string` of each
    /// substitution, joined by one `concat`.
    fn parse_template(&mut self) -> PResult<Expr> {
        // A part's slot is named by its start (a string's by its token's).
        let mut parts: u32 = 0;
        let mut units = alloc::vec::Vec::new();
        loop {
            let tok = self.tok;
            units.clear();
            self.lx.cook_template(&tok, &mut units)?;
            if !units.is_empty() {
                let idx = self.string_const(&units)?;
                self.code().push_const(idx);
                parts = self.template_part(parts);
            }
            if matches!(
                tok.kind,
                TokenKind::NoSubstTemplate | TokenKind::TemplateTail
            ) {
                self.next()?;
                break;
            }
            self.next()?;
            self.parse_expr(false)?;
            self.mark(tok.end - 2);
            self.code().to_string();
            parts = self.template_part(parts);
            if !self.is(TokenKind::RBrace) {
                return syntax(self.tok.start, "expected '}' after template expression");
            }
            self.tok = self.lx.rescan_template_continuation(self.tok)?;
        }
        match parts {
            0 => {
                let idx = self.string_const(&[])?;
                self.code().push_const(idx);
            }
            1 => {}
            n => self.code().concat(n as u16),
        }
        Ok(Expr::Value)
    }

    /// The template of a tagged template, after the tag and `this`: pushes the
    /// template object and the substitutions, returns the argument count. The object is
    /// described by constants (cooked strings, `undefined` for an invalid escape, and
    /// raw strings) and created once per site by `get_template_object` (D1362).
    fn parse_tagged_template(&mut self) -> PResult<u16> {
        let site = self.add_const(crate::value::Value::UNDEFINED);
        self.code().get_template_object(site);
        // The template object is named by the template, a substitution by its start.
        let mut cooked: alloc::vec::Vec<crate::value::Value> = alloc::vec::Vec::new();
        let mut raw: alloc::vec::Vec<crate::value::Value> = alloc::vec::Vec::new();
        let mut units = alloc::vec::Vec::new();
        let mut argc: u32 = 1;
        loop {
            let tok = self.tok;
            units.clear();
            let c = match self.lx.cook_template(&tok, &mut units) {
                Ok(_) => crate::value::Value::string(self.template_string(&units)?),
                Err(_) => crate::value::Value::UNDEFINED,
            };
            cooked.push_out(c);
            units.clear();
            self.lx.template_raw(&tok, &mut units);
            raw.push_out(crate::value::Value::string(self.template_string(&units)?));
            if matches!(
                tok.kind,
                TokenKind::NoSubstTemplate | TokenKind::TemplateTail
            ) {
                self.next()?;
                break;
            }
            self.next()?;
            self.parse_expr(false)?;
            argc += 1;
            if argc > u16::MAX as u32 {
                return syntax(self.tok.start, "Too many call arguments");
            }
            if !self.is(TokenKind::RBrace) {
                return syntax(self.tok.start, "expected '}' after template expression");
            }
            self.tok = self.lx.rescan_template_continuation(self.tok)?;
        }
        // CONSTS[site] = start of `n, cooked x n, raw x n`.
        let start = self.f.consts.len() as u32;
        let n = cooked.len();
        self.f.consts.push_out(crate::value::Value::int(n as i32));
        self.f.consts.extend(cooked);
        self.f.consts.extend(raw);
        self.f.consts[site as usize] = crate::value::Value::int(start as i32);
        Ok(argc as u16)
    }

    /// A string for a template object.
    fn template_string(&mut self, units: &[u16]) -> PResult<crate::value::Str> {
        self.alloc_units(units)
    }

    /// Counts a pushed template part, joining early when the count would not fit.
    fn template_part(&mut self, parts: u32) -> u32 {
        let parts = parts + 1;
        if parts == u16::MAX as u32 {
            self.code().concat(u16::MAX);
            return 1;
        }
        parts
    }

    /// `[a, , ...b]`: up to `STACK_ELEMS` leading elements go on the stack for one
    /// `array_from`; holes, spreads and the rest are appended one by one.
    fn parse_array(&mut self) -> PResult<Expr> {
        const STACK_ELEMS: u16 = 256;
        // An element's slot is named by its start, the array under construction's by
        // the `[`.
        self.next()?;
        let mut on_stack: u16 = 0;
        let mut appending = false;
        loop {
            match self.tok.kind {
                TokenKind::RBracket => break,
                TokenKind::Comma => {
                    self.start_appending(&mut appending, on_stack);
                    self.code().array_hole();
                    self.next()?;
                    continue;
                }
                TokenKind::Ellipsis => {
                    self.start_appending(&mut appending, on_stack);
                    self.next()?;
                    self.parse_assign(false)?;
                    self.code().array_spread();
                }
                _ => {
                    self.parse_assign(false)?;
                    if appending {
                        self.code().array_push();
                    } else {
                        on_stack += 1;
                        if on_stack == STACK_ELEMS {
                            self.start_appending(&mut appending, on_stack);
                        }
                    }
                }
            }
            if !self.eat(TokenKind::Comma)? {
                break;
            }
        }
        self.expect(TokenKind::RBracket, "]")?;
        if !appending {
            self.code().array_from(on_stack);
        }
        Ok(Expr::ArrayLit)
    }

    fn start_appending(&mut self, appending: &mut bool, on_stack: u16) {
        if !*appending {
            self.code().array_from(on_stack);
            *appending = true;
        }
    }

    /// `{ a: 1, b, [k]: v, m() {}, get x() {}, set x(v) {}, __proto__: p, ...o }`.
    fn parse_object(&mut self) -> PResult<Expr> {
        self.next()?;
        self.code().object();
        let mut seen_proto = false;
        while !self.is(TokenKind::RBrace) {
            let tok = self.tok;
            if tok.kind == TokenKind::Ellipsis {
                self.next()?;
                self.parse_assign(false)?;
                self.code().copy_data_props(0);
            } else {
                self.parse_property(tok, &mut seen_proto)?;
            }
            if !self.eat(TokenKind::Comma)? {
                break;
            }
        }
        self.expect(TokenKind::RBrace, "}")?;
        Ok(Expr::ObjectLit)
    }

    /// A property name: `Some(atom)` for a static one, `None` for a computed one (the
    /// key is then on the stack).
    pub(super) fn parse_property_key(&mut self) -> PResult<Option<Atom>> {
        let tok = self.tok;
        match tok.kind {
            TokenKind::LBracket => {
                self.next()?;
                self.parse_assign(false)?;
                self.expect(TokenKind::RBracket, "]")?;
                Ok(None)
            }
            TokenKind::String => {
                let a = self.cooked_string_atom()?;
                self.next()?;
                Ok(Some(a))
            }
            TokenKind::Number => {
                let lit = self.lx.number_literal(&tok);
                let n = crate::num::literal_digits_value(lit.base.radix(), lit.digits);
                let a = self.atom_of_number(n)?;
                self.next()?;
                Ok(Some(a))
            }
            TokenKind::BigInt => {
                let s = self.bigint_literal()?.to_string_radix(10);
                let a = self.heap.atom_str(s.as_str())?;
                self.next()?;
                Ok(Some(a))
            }
            k if k.is_identifier_name() => {
                let a = self.ident_atom()?;
                self.next()?;
                Ok(Some(a))
            }
            _ => syntax(tok.start, "invalid property name"),
        }
    }

    fn parse_property(&mut self, tok: crate::lexer::Token, seen_proto: &mut bool) -> PResult<()> {
        // `get`/`set`/`async` are prefixes only when a property name follows (for
        // `async`, on the same line).
        let prefix = if matches!(tok.kw, Kw::Get | Kw::Set | Kw::Async)
            && tok.kind == TokenKind::Ident
            && !tok.has_escape()
        {
            let next = self.peek();
            let starts = (next.kind.is_identifier_name()
                || matches!(
                    next.kind,
                    TokenKind::String
                        | TokenKind::Number
                        | TokenKind::BigInt
                        | TokenKind::LBracket
                        | TokenKind::PrivateName
                        | TokenKind::Star
                ))
                && !(tok.kw == Kw::Async && next.newline_before());
            if starts {
                self.next()?;
                Some(tok.kw)
            } else {
                None
            }
        } else {
            None
        };
        let is_async = prefix == Some(Kw::Async);
        let prefix = prefix.filter(|&p| p != Kw::Async);
        let is_gen = if prefix.is_none() {
            self.eat(TokenKind::Star)?
        } else {
            if self.is(TokenKind::Star) {
                return syntax(self.tok.start, "invalid property name");
            }
            false
        };
        if self.is(TokenKind::PrivateName) {
            return syntax(self.tok.start, "invalid property name");
        }
        let key_tok = self.tok;
        let key = self.parse_property_key()?;
        if let Some(p) = prefix {
            // An accessor.
            let (kind, prefix_id, word) = if p == Kw::Get {
                (FuncKind::Getter, 1, "get ")
            } else {
                (FuncKind::Setter, 2, "set ")
            };
            let name = match key {
                Some(a) => {
                    let mut n = alloc::string::String::from(word);
                    n.push_str(&self.heap.atom_name(a));
                    self.heap.atom_str(&n)?
                }
                None => Atom::NULL,
            };
            let child = self.parse_method_function(kind, name, tok.start, (false, false))?;
            self.code().fclosure(child);
            match (key, kind) {
                (Some(a), FuncKind::Getter) => self.code().define_getter(a),
                (Some(a), _) => self.code().define_setter(a),
                (None, FuncKind::Getter) => {
                    self.code().set_function_name(prefix_id);
                    self.code().define_getter_elem()
                }
                (None, _) => {
                    self.code().set_function_name(prefix_id);
                    self.code().define_setter_elem()
                }
            }
            return Ok(());
        }
        let method_start = self.is(TokenKind::LParen) || (self.ts && self.is(TokenKind::Lt));
        if (is_async || is_gen) && !method_start {
            return syntax(self.tok.start, "invalid property name");
        }
        match self.tok.kind {
            _ if method_start => {
                let child = self.parse_method_function(
                    FuncKind::Method,
                    key.unwrap_or(Atom::NULL),
                    if is_async || is_gen {
                        tok.start
                    } else {
                        key_tok.start
                    },
                    (is_async, is_gen),
                )?;
                self.code().fclosure(child);
                match key {
                    Some(a) => self.code().define_method(a),
                    None => {
                        self.code().set_function_name(0);
                        self.code().define_method_elem()
                    }
                }
            }
            TokenKind::Colon => {
                self.next()?;
                // A literal `__proto__: v` sets the prototype (not for computed or
                // shorthand keys).
                let is_proto = key.is_some()
                    && matches!(key_tok.kind, TokenKind::Ident | TokenKind::String)
                    && self.lx_text_is(key_tok, "__proto__");
                if is_proto {
                    self.parse_assign(false)?;
                    if *seen_proto {
                        // (Duplicates are fine in a destructuring pattern, which is
                        // parsed by compiler/pattern.rs instead.)
                        return syntax(self.tok.start, "duplicate __proto__ property name");
                    }
                    *seen_proto = true;
                    self.code().set_proto();
                    return Ok(());
                }
                let value_start = self.tok.start;
                match key {
                    Some(a) => {
                        self.parse_named(a, |p| p.parse_assign(false))?;
                    }
                    None => {
                        self.code().to_propkey();
                        self.parse_assign(false)?;
                    }
                }
                match key {
                    Some(a) => self.code().define_field(a, 0),
                    None => {
                        // NamedEvaluation with a computed key happens at run time.
                        if self.last_anon_fn == Some((value_start, self.prev_end)) {
                            self.code().set_function_name(0);
                        }
                        self.code().define_elem()
                    }
                }
            }
            TokenKind::Comma | TokenKind::RBrace if key_tok.kind == TokenKind::Ident => {
                if key_tok.kw == Kw::Yield {
                    return syntax(key_tok.start, "unexpected 'yield' keyword");
                }
                if key_tok.is_escaped_reserved() || key_tok.kw.is_strict_reserved() {
                    return syntax(key_tok.start, "invalid property name");
                }
                if key_tok.kw == Kw::Await && self.await_reserved() {
                    return syntax(self.tok.start, "expecting ':'");
                }
                let a = key.unwrap_or(Atom::NULL);
                if key_tok.kw == Kw::Arguments {
                    self.note_arguments(key_tok.start)?;
                }
                let r = self.name_ref(a, key_tok.start);
                self.mark(key_tok.start);
                self.code().name_get(r);
                self.code().define_field(a, 0);
            }
            _ => return syntax(self.tok.start, "expecting '}'"),
        }
        Ok(())
    }

    /// The source text of a token (identifiers cooked).
    fn lx_text_is(&mut self, tok: crate::lexer::Token, s: &str) -> bool {
        if tok.kind == TokenKind::String {
            let mut units = alloc::vec::Vec::new();
            self.lx.cook_string(&tok, &mut units);
            return units.iter().copied().eq(s.encode_utf16());
        }
        self.lx.ident_value(&tok, &mut self.buf8) == s.as_bytes()
    }
}
