//! Rule R-SPREAD-REST: positions survive a spread into a rest parameter.
//!
//! ECMA-262 13.3.8.1 ArgumentListEvaluation: the argument list of
//! `f(x0, .., x(fixed-1), ...a)` is the plain arguments and then the values
//! the iteration of `a` yields, in order. 23.1.5.1
//! %ArrayIteratorPrototype%.next: the `k`th value of an Array's intrinsic
//! iteration is `Get(a, k)`. 10.2.11 FunctionDeclarationInstantiation with
//! 8.6.3 BindingRestElement: the rest array is CreateArrayFromList of the
//! arguments from position `n` on (`n` named parameters), in order.
//!
//! So index `j` of the rest array holds argument position `n + j`: the
//! plain argument `x(n+j)` below `fixed`, else the `(n + j - fixed)`th value
//! of the spread. This is rule SPREAD-POS (`Model::spread_pos_bind`) carried
//! on past the named parameters, from the same two nodes of the call
//! (`SpreadPosArgs`): `src` (the tokens read by index) and `joined` (what
//! every other value yields), and the same `Cons::SpreadForeign` join.
//!
//! - Plain arguments are stored under their own index (the binding's exact
//!   store, `Model::binding_rest_input`).
//! - The elements of the rest array take every value the spread yields
//!   (`Model::rest_spread_bind`), so a reader with an index that is not
//!   known, an iteration or a second spread misses none, at an index no
//!   slot was born for either. That store moves no element
//!   (`Model::rest_spread_sites`): the array stays index-exact.
//! - Index slot `j` (from `fixed - n` on) takes the read of `src` under the
//!   constant index `j + n - fixed` and every value of `joined` and of the
//!   foreign join: a value without positions may stand at any index, so
//!   each slot holds it; nothing is dropped. A slot is bound when it is
//!   born (`Model::index_slot`: a constant read, a binding store) and when
//!   the call arrives at a token that has it.
//!
//! Monotone: calls of a token, slots and bindings only grow; a source that
//! stops iterating intrinsically is passed to `joined`
//! (`settle_spread_other`) and so reaches every slot. A rest array that is
//! merged for any other reason (`index_slots_merge`) reads its elements,
//! which hold all of it.
//!
//! The read of slot `j` asks the source for slot `j + d`, `d = n - fixed`.
//! With `d <= 0` the index never rises along a chain of forwards, so the
//! demand ends; `d > 0` is not bound by this rule (the call keeps the
//! store at an unknown index).

use crate::delta::Tokens;
use crate::model::*;

/// One call binding of a rest node: `Cons::RestSpread` on `rest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RestSpreadSrc {
    rest: NodeId,
    src: NodeId,
    joined: NodeId,
    foreign: NodeId,
    d: i32,
    region: NodeId,
}

pub(crate) mod sabotage {
    pub(crate) const OFF: u8 = 1;
    pub(crate) const OTHER: u8 = 2;
    pub(crate) const ANY: u8 = 3;
    pub(crate) const SWAP: u8 = 4;
}

impl Model {
    /// `Cons::RestSpread` on rest node `n`: each rest array that arrives
    /// takes the call as one of its positional sources; the slots it has
    /// are bound now, a slot born later in `index_slot`.
    pub(crate) fn apply_rest_spread(&mut self, n: NodeId, c: &Cons, toks: Tokens<'_>) {
        let Cons::RestSpread {
            src,
            joined,
            foreign,
            d,
            region,
        } = *c
        else {
            return;
        };
        let s = RestSpreadSrc {
            rest: n,
            src,
            joined,
            foreign,
            d,
            region,
        };
        for &t in toks {
            if t == TOP || !self.is_rest_arr(t) {
                continue;
            }
            let list = self.rest_spread_srcs.entry(t).or_default();
            if list.contains(&s) {
                continue;
            }
            list.push(s);
            let slots: Vec<u32> = self
                .field_keys
                .get(&t)
                .map(|ks| ks.iter().filter_map(|&a| self.index_slot_atom(a)).collect())
                .unwrap_or_default();
            for j in slots {
                self.rest_spread_slot(s, j);
            }
        }
    }

    /// Index slot `i` of `t` was born: every positional source of `t`
    /// gives it its value.
    pub(crate) fn rest_spread_slot_born(&mut self, t: Tok, i: u32) {
        let Some(list) = self.rest_spread_srcs.get(&t) else {
            return;
        };
        for s in list.clone() {
            self.rest_spread_slot(s, i);
        }
    }

    /// Index `j` of the rest arrays of `s.rest` takes argument position
    /// `n + j` of the call: a binding store under `[[Index j]]`
    /// (`Model::rest_elem_node`) of the positional read and the joins.
    fn rest_spread_slot(&mut self, s: RestSpreadSrc, j: u32) {
        let Some(k) = (j as i64 + s.d as i64).try_into().ok() else {
            // A plain argument's index: its own store binds it.
            return;
        };
        let k: u32 = k;
        if !self.rest_spread_bound.insert((s, j)) {
            return;
        }
        let relay = self.node_named("elems-into", || format!("elems-into({}@{j})", s.rest));
        if self.rest_spread_sabotage != sabotage::OTHER {
            self.edge(s.joined, relay);
            self.edge(s.foreign, relay);
        }
        let k = match self.rest_spread_sabotage == sabotage::SWAP {
            true => k + 1,
            false => k,
        };
        let idx = self.index_literal(k);
        self.cons(
            s.src,
            Cons::IdxLoad {
                idx,
                dst: relay,
                shape: 0,
                enumerable: false,
                kept: false,
                conv: false,
                region: s.region,
            },
        );
        let key = Key::Named(self.internal_atom(&format!("[[Index{j}]]")));
        let site = self.anon_store_site();
        self.rest_bind_sites.insert(site);
        self.cons(
            s.rest,
            Cons::Store {
                key,
                src: relay,
                site,
                region: s.region,
            },
        );
    }
}
