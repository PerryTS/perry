//! Numeric ranges, arithmetic, console formatting and tag probes.

use super::*;

impl Model {
    pub(super) fn apply_ops(&mut self, n: NodeId, c: &Cons, toks: Tokens<'_>, prim: u16) {
        match *c {
            Cons::Range {
                op,
                other,
                dst,
                right,
            } => {
                // A code rule clips the operand's Strings by the literal's
                // code; its result is a code interval (`Node::crange`).
                if let RangeOp::SClip(k) = op {
                    let me = self.crange_input(n);
                    let ot = if other == NO_NODE {
                        Iv::TOP
                    } else {
                        self.crange_input(other)
                    };
                    let (l, r) = if right { (ot, me) } else { (me, ot) };
                    let iv = crate::model::range::eval(RangeOp::Clip(k), l, r);
                    if crate::solve::grow_crange(&mut self.nodes[dst as usize], iv) {
                        let d = &mut self.nodes[dst as usize];
                        if !d.in_wl() {
                            d.set_in_wl(true);
                            self.wl.push_back(dst);
                        }
                    }
                    return;
                }
                let iv = if op == RangeOp::ToNumber {
                    self.to_number_range(n)
                } else {
                    // Rule NUM-PART: of an operand holding Numbers and
                    // Strings only, its Numbers alone take part (a) in a
                    // Number sum (ECMA-262 13.15.3 step 1.c: a pair with a
                    // String is a concatenation) and (b) as the guarded
                    // value of a clip (the clip bounds the guarded value's
                    // Numbers; its Strings pass as they are). A clip's bound
                    // operand converts (7.2.13, 7.2.14), so it keeps
                    // `range_input`.
                    let clip = matches!(op, RangeOp::Clip(_));
                    let input = |m: &Self, x: NodeId, part: bool| {
                        let nd = &m.nodes[x as usize];
                        if part
                            && nd.pts.is_empty()
                            && nd.prim & prim::NUM != 0
                            && nd.prim & !(prim::NUM | prim::STR) == 0
                        {
                            nd.range()
                        } else {
                            m.range_input(x)
                        }
                    };
                    let me = input(self, n, op == RangeOp::Add || (clip && !right));
                    let ot = if other == NO_NODE {
                        Iv::EMPTY
                    } else {
                        input(self, other, op == RangeOp::Add || (clip && right))
                    };
                    let (l, r) = if right { (ot, me) } else { (me, ot) };
                    if self.range_sabotage && op == RangeOp::Add {
                        l
                    } else if self.exact_rule_sabotage && op == RangeOp::Add {
                        // Negative control (`exactrule`): a sum is the hull
                        // of its operands, not their sum.
                        l.join(r)
                    } else {
                        self.const_numbers
                            .then(|| crate::model::range::eval_exact(op, l, r))
                            .flatten()
                            .unwrap_or_else(|| {
                                let iv = crate::model::range::eval_with(op, l, r, self.zero_sign);
                                if self.zero_sign_nz_sabotage && op == RangeOp::Mul {
                                    iv.strip()
                                } else {
                                    iv
                                }
                            })
                    }
                };
                // Rule INT-OR-NAN: ToNumber/ToNumeric of an operand with no
                // fraction (NaN, an infinity, an integer within 2^53) has
                // none; `x + 1`, `x - 1` and `++`/`--` of one keep it (past
                // 2^53 a unit step rounds back to 2^53; NaN and the
                // infinities stay).
                let frac = !iv.within(Iv::int(-(1i64 << 53), 1i64 << 53))
                    && match op {
                        RangeOp::ToNumber => !self.no_frac_number(n, false),
                        RangeOp::Step(_) => !self.no_frac_number(n, true),
                        RangeOp::Add | RangeOp::Sub if other != NO_NODE => {
                            let one = Iv::int(-1, 1);
                            let (a, b) = if right { (other, n) } else { (n, other) };
                            let (ia, ib) = (self.range_input(a), self.range_input(b));
                            !((ib.within(one) && self.no_frac_number(a, true))
                                || (op == RangeOp::Add
                                    && ia.within(one)
                                    && self.no_frac_number(b, true)))
                        }
                        _ => true,
                    };
                let d = &mut self.nodes[dst as usize];
                let mut grew = if self.exact_rules {
                    crate::solve::grow_rule_range(d, iv)
                } else {
                    crate::solve::grow_range(d, iv)
                };
                if frac && !d.frac() {
                    d.set_frac(true);
                    d.set_drange(true);
                    grew = true;
                }
                if grew {
                    let d = &mut self.nodes[dst as usize];
                    if !d.in_wl() {
                        d.set_in_wl(true);
                        self.wl.push_back(dst);
                    }
                }
            }
            Cons::Arith { dst, other } => {
                let mut out = 0u16;
                // Objects go through ToPrimitive (user valueOf/toString).
                // ECMA-262 13.15.3: a BigInt beside a Number throws, so the
                // BigInt reaches the result only when `other` may be one.
                let big = if self.may_be_bigint(other) {
                    prim::BIGINT
                } else {
                    0
                };
                let objs = prim::NUM | big;
                if !toks.is_empty() {
                    out |= objs;
                }
                if prim & prim::BIGINT != 0 {
                    out |= big;
                }
                if prim & (prim::NUM | prim::STR | prim::BOOL | prim::NULL | prim::UNDEF) != 0 {
                    out |= prim::NUM;
                }
                if out != 0 {
                    self.add_prim(dst, out);
                }
            }
            // Rule K7: the case map of the receiver keeps its infix entries.
            // Rule CONSOLE-PCT: a first argument that may hold `%` lets the
            // specifiers consume the later arguments.
            Cons::ConsoleFormat {
                reason,
                agg,
                region,
            } => {
                // Rule R2: `%o` formats its argument with depth 4
                // (util_format.rs:415), every other specifier under the
                // call's limit.
                let floor = if self.may_hold_pct_o(n) {
                    INSPECT_PCT_O_LIMIT
                } else {
                    INSPECT_DEFAULT_LIMIT
                };
                let fired = self.nodes[agg as usize]
                    .cons
                    .iter()
                    .filter_map(|c| match c {
                        Cons::Implicit {
                            proto: Protocol::Inspect(at),
                            ..
                        } => Some(at.limit),
                        _ => None,
                    })
                    .max()
                    .is_some_and(|l| l >= floor.max(self.inspect_raised));
                if !fired && self.may_hold_percent(n) {
                    // `PERRY_WPF_IMPLSRC=1`: the first argument that lets
                    // the specifiers consume (its tokens and String entries).
                    if crate::solve::implsrc_on() {
                        self.console_pct_why(n);
                    }
                    self.console_inspect(agg, reason, false, region, floor, true);
                }
            }
            Cons::ObjTagProbe { t, key } => {
                // What each [[Get]] may give without another string: 7.1.1
                // GetMethod(@@toPrimitive) is undefined for undefined and
                // null; 7.1.1.1 OrdinaryToPrimitive skips a `toString` or
                // `valueOf` that is not callable (every primitive: with
                // neither left it throws, no string), so only the
                // intrinsic functions may be objects there; 20.1.3.6 step
                // 15 uses the builtin tag for a @@toStringTag that is not
                // a String. The read gives `undefined` beside the inherited
                // member while the own key is not surely present.
                // Rule R-KEY-OBJECT (`OBJKEY_PROBE`): hint string calls
                // `toString` first; only a `toString` that may be no
                // function lets `valueOf` run (7.1.1.1 step 3), which is
                // probed from then on (`objkey_probe_value_of`).
                let for_key = key & crate::model::OBJKEY_PROBE != 0;
                let key = key & !crate::model::OBJKEY_PROBE;
                if for_key && key == 1 && prim != 0 {
                    self.objkey_probe_value_of(t);
                }
                let prim_ok = match key {
                    0 => prim::UNDEF | prim::NULL,
                    3 => !prim::STR,
                    _ => !0,
                };
                let own = key == crate::model::OWN_TO_STRING_PROBE;
                let name = if key == 1 || own {
                    "toString"
                } else {
                    "valueOf"
                };
                // Rule R-DEFKEY-CONV: a function that is not relinked
                // inherits its `toString` from %Function.prototype%
                // (20.2.3.5), a member the lock keeps (perry-abi lock.rs:
                // neither replaced nor deleted). The chain read also gives
                // %Object.prototype.toString%, which that member shadows; the
                // function's own `toString` is probed beside it.
                let func = (key == 1 || own) && matches!(self.toks[t as usize], TokKind::Func(..));
                let ok = prim & !prim_ok == 0
                    && toks.iter().all(|&f| {
                        (key == 1 || key == 2) && self.object_proto_native(f, name)
                            || func && self.proto_native(f, "Function", name)
                    });
                match (ok, for_key) {
                    (true, _) => {}
                    (false, true) => self.objkey_widen(t),
                    (false, false) => self.objtag_widen(t),
                }
            }
            Cons::CaseMap { dst, upper } => {
                let strs = self.case_map_strs(n, upper);
                let strs = self.generated_strs(strs);
                self.add_s(dst, &[], prim::STR, strs);
            }
            _ => unreachable!(),
        }
    }
    /// ECMA-262 13.15.3 ApplyStringOrNumericBinaryOperator: ToNumeric of
    /// both operands, and a TypeError when one is a BigInt and the other a
    /// Number. `other` (a binary operator's other operand) may be a BigInt
    /// after ToNumeric when it holds a BigInt or any value whose
    /// ToPrimitive may return one (an object, ⊤); `NO_NODE` (a
    /// unary operator) puts no condition.
    pub(in crate::solve) fn may_be_bigint(&self, other: NodeId) -> bool {
        if other == NO_NODE {
            return true;
        }
        let o = &self.nodes[other as usize];
        o.prim & prim::BIGINT != 0 || !o.pts.is_empty()
    }
}
