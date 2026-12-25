//! `+`, string and RegExp builtins, and viewed buffers.

use super::*;

impl Model {
    pub(super) fn apply_strings(&mut self, n: NodeId, c: &Cons, toks: Tokens<'_>, prim: u16) {
        match *c {
            Cons::Plus {
                nested,
                key,
                str,
                num,
                other,
                right,
            } => {
                let mut s = 0u16;
                let mut k = 0u16;
                // Objects go through ToPrimitive (user valueOf/toString): a
                // String or a numeric value. Markers as in `Arith`; a BigInt
                // sum needs both operands to be BigInts (as in `Arith`).
                let big = if self.may_be_bigint(other) {
                    prim::BIGINT
                } else {
                    0
                };
                if toks.iter().any(|&t| !self.beside_values(t)) {
                    s |= prim::STR;
                    k |= prim::NUM | big;
                } else {
                    for &t in toks {
                        if self.beside_markers.contains(&t) {
                            let later = self.beside_arith.entry(t).or_default();
                            later.push((str, prim::STR));
                            later.push((num, prim::NUM | prim::BIGINT));
                        }
                    }
                }
                if prim & prim::STR != 0 {
                    s |= prim::STR;
                }
                // The pair's strings are computed by whichever operand is
                // reached last: a value arriving here after a String (or an
                // object, ToPrimitive) on the other side makes the result a
                // String too, whatever this side holds. A marker there is no
                // value (as on this side, above).
                if other != NO_NODE && (prim != 0 || !toks.is_empty()) {
                    let o = &self.nodes[other as usize];
                    if o.prim & prim::STR != 0
                        || o.pts
                            .to_sorted()
                            .into_iter()
                            .any(|t| !self.beside_values(t))
                    {
                        s |= prim::STR;
                    }
                }
                if prim & prim::BIGINT != 0 {
                    k |= big;
                }
                if prim & (prim::NUM | prim::BOOL | prim::NULL | prim::UNDEF) != 0 {
                    k |= prim::NUM;
                }
                if s != 0 {
                    // Rule M3: the result's strings are the pair's
                    // (`plus_strs`); nothing while one operand holds no
                    // value yet (its own rule adds them when it does).
                    let (strs, gated) = match (other, right) {
                        (NO_NODE, _) => (STRS_TOP, false),
                        (o, false) => {
                            self.objtag_sink = Some(str);
                            let r = self.plus_strs_at(n, o, nested, key);
                            self.objtag_sink = None;
                            r
                        }
                        (o, true) => {
                            self.objtag_sink = Some(str);
                            let r = self.plus_strs_at(o, n, nested, key);
                            self.objtag_sink = None;
                            r
                        }
                    };
                    if gated && strs != STRS_TOP {
                        self.realm_str_dsts.push(str);
                    }
                    if strs != STRS_NONE {
                        let strs = self.generated_strs(strs);
                        self.add_s(str, &[], s, strs);
                    }
                }
                if k != 0 {
                    self.add_prim(num, k);
                }
            }
            Cons::ArrayLenArg { dst } => {
                self.add_tokens(dst, toks, prim & !prim::NUM);
            }
            Cons::ViewedBuffer { view, fresh, share } => {
                let a = self.internal_atom(VIEWED_BUFFER);
                let f = self.field(view, a);
                let mut made = prim != 0;
                for &t in toks {
                    if t == TOP {
                        self.add_top(f, |_| {
                            "buffer of a view over a value of unknown code".into()
                        });
                        continue;
                    }
                    let what = match self.toks[t as usize] {
                        TokKind::Obj(tm, _) => match self.tmpls[tm as usize].kind {
                            TmplKind::BObj { what, .. } => what,
                            _ => "",
                        },
                        _ => "",
                    };
                    match (share, what) {
                        (true, "TypedArray" | "Buffer" | "DataView") => {
                            let src = self.field(t, a);
                            self.edge(src, f);
                        }
                        (false, "ArrayBuffer" | "SharedArrayBuffer") => self.add_tok(f, t),
                        _ => made = true,
                    }
                }
                if let (true, false, Some(fresh)) = (made, share, fresh) {
                    self.add_tok(f, fresh);
                }
            }
            // Rule RT: an `exec` record's derived captures.
            // Rule M6: String.prototype.replace of constants.
            Cons::StrReplace {
                dst,
                recv,
                search,
                repl,
            } => {
                if let Some(s) = self.replace_strs(recv, search, repl) {
                    let s = self.generated_strs(s);
                    self.add_s(dst, &[], prim::STR, s);
                }
            }
            // Rule R-HTML-WRAP: CreateHTML, normalize and trim of the String
            // entries of the receiver.
            Cons::TextOp { dst, recv, arg, op } => self.text_op(dst, recv, arg, op),
            // Rule R-SPLIT-CONST: String.prototype.split of constants.
            Cons::StrSplit { dst, recv, sep } => match self.split_strs(recv, sep) {
                Some(Some(s)) => {
                    let s = self.run_born(s);
                    self.add_s(dst, &[], prim::STR, s);
                }
                Some(None) => self.add_prim(dst, prim::STR),
                None => {}
            },
            // Rules KEY2a / KEY2b: indexOf / lastIndexOf and substring of
            // constants.
            Cons::StrIndex {
                dst,
                recv,
                search,
                last,
            } => self.str_index(dst, recv, search, last),
            Cons::StrSubstring {
                dst,
                recv,
                start,
                end,
            } => self.str_substring(dst, recv, start, end),
            // Rule R-STR-FINITE (i): an index read of String constants.
            Cons::StrAt { dst, recv, key } => self.str_at(dst, recv, key),
            // Rule M9: RegExp.prototype[@@replace] of a global one-class
            // pattern.
            Cons::ClassReplace { dst, tok, repl } => {
                if let Some(s) = self.class_replace_strs(tok, repl) {
                    if s != STRS_TOP {
                        self.realm_str_dsts.push(dst);
                    }
                    let s = self.generated_strs(s);
                    self.add_s(dst, &[], prim::STR, s);
                }
            }
            // Rule M7: the pattern of `new RegExp(P)`.
            Cons::RegExpPattern { tok } => self.regexp_pattern(n, tok),
            Cons::Captures { rec, pat } => {
                for (g, p, s) in self.capture_strs(n, pat) {
                    if p != 0 {
                        let slot = self.index_slot(rec, g);
                        let s = self.run_born(s);
                        self.add_s(slot, &[], p, s);
                    }
                }
            }
            Cons::ConvBufferWatch { ta, look } if look == NO_NODE => {
                // What ToPrimitive finds on the buffer: the realm's
                // `Object.prototype.valueOf` / `toString` keep nothing
                // (20.1.3.7 returns ToObject(this), 20.1.3.6 a String), an
                // absent `@@toPrimitive` is `undefined`; anything else runs
                // with `this` = the buffer.
                for &v in toks {
                    if !crate::builtins::to_prim_native(self, v) {
                        let r = self.reason("B1 ToPrimitive of a converted .buffer read");
                        self.mark_hard(ta, Hard::B1Exposed, r);
                    }
                }
            }
            Cons::ConvBufferWatch { ta, look } => {
                for &b in toks {
                    if b == TOP
                        || self.is_marker(b)
                        || matches!(self.toks[b as usize], TokKind::Proxy(_))
                    {
                        let r = self.reason("B1 ToPrimitive of a converted .buffer read");
                        self.mark_hard(ta, Hard::B1Exposed, r);
                        continue;
                    }
                    // Getters under the protocol's keys, and under
                    // `@@toStringTag` (read by Object.prototype.toString),
                    // run with `this` = the buffer.
                    for k in [WK_TO_PRIMITIVE, "valueOf", "toString", WK_TO_STRING_TAG] {
                        let key = Key::Named(self.atom(k));
                        self.accessor_walk(
                            b,
                            b,
                            key,
                            ChainAct::Lookup {
                                dst: look,
                                setter: false,
                            },
                        );
                    }
                }
            }
            Cons::ShareBuffer { ta } => {
                for &t in toks {
                    let shared = t == TOP
                        || matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                            if self.tmpls[tm as usize].kind.typed_storage());
                    if shared {
                        let r = self.reason("B1 typed array over a shared buffer");
                        self.mark_hard(ta, Hard::B1Exposed, r);
                    }
                }
            }
            _ => unreachable!(),
        }
    }
}
