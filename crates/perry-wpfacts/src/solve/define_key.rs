//! Rule R-DEFKEY-CONV: a define under a computed key defines under the
//! names the CONVERTED key has.

use super::*;
use crate::model::DefineAny;

/// What `ToString` of a resolve or reject function is: 20.2.3.5
/// Function.prototype.toString step 3 returns a NativeFunction text, and
/// 27.2.1.3 CreateResolvingFunctions makes both functions with the name "".
const SETTLE_FN_TEXT: &str = "function () { [native code] }";

/// The primitives the converted key holds as their one ToString text.
/// `undefined` is left as it is, any name to a define: a key that holds only
/// `undefined` may be a declared name with no value here.
const KEY_TEXT_PRIMS: u16 = prim::NULL | prim::BOOL;

impl Model {
    /// The computed define `d` (rule `c`), decided again as its receiver,
    /// its key or an accessor function grows.
    ///
    /// Rule R-ANNEXB-CALLABLE, ECMA-262 B.2.2.2 `__defineGetter__` /
    /// B.2.2.3 `__defineSetter__` step 2: when the function argument is not
    /// callable the call throws a TypeError before it converts the key, so
    /// it defines nothing. The rule also sits on that argument.
    ///
    /// Rule R-DEFKEY-CONV, B.2.2.2 / B.2.2.3 step 3 and 20.1.2.4
    /// Object.defineProperty step 2: the property is ToPropertyKey(P)
    /// (7.1.19). The define reads the converted key
    /// (`converted_define_key`), never the objects `P` held.
    /// The define on a built-in object or function (`Cons::AccessorKeyed`)
    /// reads the same converted key (rule R-DEFKEY-REALM).
    /// `PERRY_FACTS_SABOTAGE=defkey-throws`: a define without a callable
    /// defines; `defkey-never`: one with a callable does not.
    pub(super) fn define_by_property_key(&mut self, d: DefineAny, c: &Cons) {
        if d.annexb && self.define_key_sabotage != 1 {
            let callable = self.define_key_sabotage != 2
                && (self.may_hold_callable(d.get) || self.may_hold_callable(d.set));
            if !callable {
                return;
            }
        }
        let key = self.converted_define_key(d.key, c).unwrap_or(d.key);
        self.define_computed_key(DefineAny { key, ..d });
    }

    /// The node of ToPropertyKey (7.1.19) of what key node `n` of define
    /// rule `c` holds: its primitives, "[object Object]" for the objects
    /// rule R-KEY-OBJECT (`key_objects`) answers for and the text of a
    /// resolve or reject function (`settle_fn_text`). `None`: `n` itself is
    /// the key, since it holds no object or one that may be any name (⊤, an
    /// array, a Proxy, a function of the program, an object with a
    /// conversion of its own). The key objects are taken here first,
    /// whichever of the define's nodes grew: the define must not see them as
    /// they are. An object whose conversion changes later arrives on the
    /// node itself (`objkey_widen`), any name there.
    pub(super) fn converted_define_key(&mut self, n: NodeId, c: &Cons) -> Option<NodeId> {
        if self.key_object_sabotage
            || self.define_key_sabotage == 3
            || (self.nodes[n as usize].pts.is_empty()
                && self.nodes[n as usize].prim & KEY_TEXT_PRIMS == 0)
            || self.to_prim_ret_nodes.contains(&n)
        {
            return None;
        }
        let toks = self.unconverted_keys(n)?;
        self.charge_step(toks.len() as u64);
        for &t in &toks {
            self.key_chain_nodes(t);
        }
        let mut texts = Vec::new();
        for t in self.key_objects(n, c, Tokens::Slice(&toks)) {
            if !self.settle_fn_text(t) {
                return None;
            }
            texts.push(t);
        }
        let k = match self.define_key_node.get(&n) {
            Some(&k) => k,
            None => {
                let k = self.node_l("define-key");
                self.nodes[k as usize].frame = self.nodes[n as usize].frame;
                self.define_key_node.insert(n, k);
                k
            }
        };
        // Two defines may share the key node: each reads the converted key
        // again when it grows on its own (`objkey_widen`). A rule the node
        // has is not added twice. `PERRY_FACTS_SABOTAGE=defkey-onerule`:
        // the first define's rule only.
        if self.define_key_sabotage != 7 || self.nodes[k as usize].cons.is_empty() {
            self.cons(k, *c);
        }
        for t in texts {
            if self.define_key_texts.insert((k, t)) {
                self.objkey_watch.entry(t).or_default().push((k, t));
                let a = self.atom(SETTLE_FN_TEXT);
                let strs = self.str_set(&[a]);
                self.add_s(k, &[], prim::STR, strs);
            }
        }
        let x = &self.nodes[n as usize];
        let (p, strs, syms) = (x.prim, x.strs, x.syms);
        if p & !KEY_TEXT_PRIMS != 0 {
            self.add_sy(k, &[], p & !KEY_TEXT_PRIMS, strs, syms);
        }
        // 7.1.17 ToString steps 4 to 6.
        for (bit, name) in [
            (prim::NULL, "null"),
            (prim::TRUE, "true"),
            (prim::FALSE, "false"),
        ] {
            if p & bit != 0 {
                let a = self.atom(name);
                let strs = self.str_set(&[a]);
                self.add_s(k, &[], prim::STR, strs);
            }
        }
        if self.define_key_sabotage != 4
            && let Some(&side) = self.objkey_node.get(&n)
        {
            let x = &self.nodes[side as usize];
            let (toks, p, strs) = (x.pts.to_sorted(), x.prim, x.strs);
            self.add_s(k, &toks, p, strs);
        }
        Some(k)
    }

    /// The prototype nodes of the chain of key object `t`, which
    /// `object_tag_chain_of` reads and does not make: a class instance has
    /// its static chain (`proto_node`) from its birth, whether or not a
    /// read asked for it before the define ran.
    fn key_chain_nodes(&mut self, t: Tok) {
        if self.objkey_never(t) {
            return;
        }
        let mut chain = vec![t];
        let mut i = 0;
        while i < chain.len() {
            let pn = self.proto_node(chain[i]);
            i += 1;
            for p in self.nodes[pn as usize].pts.to_sorted() {
                if matches!(self.toks[p as usize], TokKind::Proto(_)) && !chain.contains(&p) {
                    chain.push(p);
                }
            }
        }
        self.charge_step(chain.len() as u64);
    }

    /// The objects of key node `n` that `key_objects` has to look at:
    /// those it left undecided when it saw the same set (`ObjKeyMemo`), all
    /// of them otherwise. `None`: one of them is any name for good.
    fn unconverted_keys(&self, n: NodeId) -> Option<Vec<Tok>> {
        let pts = &self.nodes[n as usize].pts;
        if let Some(m) = self.objkey_memo.get(&n)
            && m.len as usize == pts.len()
            && m.set == pts.set_id()
        {
            match m.general {
                None => return Some(m.open.clone()),
                Some(t) if !self.is_settle_fn(t) => return None,
                Some(_) => {}
            }
        }
        Some(pts.to_sorted())
    }

    /// ToPropertyKey of `t` is `SETTLE_FN_TEXT`: a resolve or reject
    /// function (`is_settle_fn`). 7.1.1 ToPrimitive with hint string finds
    /// no @@toPrimitive and 7.1.1.1 OrdinaryToPrimitive calls `toString`
    /// first, %Function.prototype.toString%. The probes read both members of
    /// `t` for good (`Cons::ObjTagProbe`), so a store on `t` or on a
    /// prototype it inherits from, also a later one, makes the key any name
    /// (`objkey_widen`); so does its escape, and unknown code that may write
    /// a built-in prototype (`settle_texts_widen`).
    fn settle_fn_text(&mut self, t: Tok) -> bool {
        if t == TOP
            || !self.is_settle_fn(t)
            || self.unseen_builtin_writer()
            || self.is_escaped(t)
            || self.hard.contains_key(&t)
            || self.super_relink.contains(&t)
            || self.accessor_keys.contains_key(&t)
        {
            return false;
        }
        self.objtag_probe_of(t, true);
        !self.objkey_open.contains(&t)
    }

    /// The [[Prototype]] of `t` is written or it gains an own accessor: a
    /// resolve or reject function may find another `toString` than
    /// %Function.prototype.toString%.
    pub(crate) fn settle_fn_changed(&mut self, t: Tok) {
        if self.objkey_probed.contains(&t) && matches!(self.toks[t as usize], TokKind::Func(..)) {
            self.objkey_widen(t);
        }
    }

    /// The realm is held: code no solve sees may write
    /// `Function.prototype`, so no resolve or reject function keeps its text.
    pub(super) fn settle_texts_widen(&mut self) {
        if !self.unseen_builtin_writer() {
            return;
        }
        let mut fns: Vec<Tok> = self.define_key_texts.iter().map(|x| x.1).collect();
        fns.sort_unstable();
        fns.dedup();
        for t in fns {
            self.objkey_widen(t);
        }
    }
}
