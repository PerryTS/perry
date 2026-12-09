//! `+`, string and RegExp builtins, and viewed buffers.

use super::*;

impl Model {
    pub(super) fn apply_strings(&mut self, n: NodeId, c: &Cons, toks: Tokens<'_>, prim: u16) {
        match *c {
            Cons::Plus {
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
                            let r = self.plus_strs(n, o);
                            self.objtag_sink = None;
                            r
                        }
                        (o, true) => {
                            self.objtag_sink = Some(str);
                            let r = self.plus_strs(o, n);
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
