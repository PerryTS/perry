//! Rules R-SLICE-POS and R-CONCAT-POS: the array `Array.prototype.slice` or
//! `Array.prototype.concat` makes keeps the positions of what it copies.
//!
//! ECMA-262 23.1.3.28 slice, steps 3-7 and 14: with a relative start `s >=
//! 0`, element `n` of the result is element `s + n` of the receiver (or
//! absent), whatever `end` is: the loop moves `k` and `n` together.
//! 23.1.3.2 concat, step 5: the items are the receiver and then the
//! arguments; a spreadable one gives its element `k` to index `n + k`, any
//! other one itself to index `n`, where `n` counts what the items before it
//! gave (their lengths, 1 for an item that is no spreadable object).
//! 23.1.3.2.1 IsConcatSpreadable: an Array whose `@@isConcatSpreadable`
//! reads `undefined` is one.
//!
//! So the result `out` is index-exact (`Model::index_slot`), and its slot
//! `i` holds:
//! - of a `slice` (`IndexCopySrc::Slice`) what the receiver's index `s + i`
//!   holds, all of its elements when the start is not one known index;
//! - of a `concat` (`IndexCopySrc::Concat`) for each item, `[lo, hi]` the
//!   interval of what the items before it give: nothing when `i < lo`; the
//!   item itself (`whole`) when `i <= hi`; of a spreadable item its element
//!   `i - lo` when `lo == hi`, else any of its elements.
//!
//! `out`'s elements (`field_any`) hold every value either way, and a write
//! into `out` that names no fixed index, a move of its elements or its
//! escape merges its slots (`index_slots_merge`), as those of an array
//! literal. The copy is one of values: a later write into `out` reaches no
//! slot of the receiver.
//!
//! The start, the lengths and the spreadability only widen while solving.
//! They are looked at once the worklist is empty (`settle_index_copies`),
//! again each time: what a slot took under the narrower fact stays in it.
//!
//! The demand of a slot ends: a copy under an offset 0 asks its source for
//! the same index, and one under another offset takes only a slot its source
//! has already (a rest array has one for each argument a call gave it, a
//! literal one for each element), else every element. (`a = a.slice(1)` in a
//! loop would ask for one index more each time.)

use crate::model::*;

/// One item of a `concat`: the values the call was given (`given`), those
/// that may be an element themselves (`whole`: all but the Arrays known
/// spreadable, `RecordOf::Spreadable`) and the elements of the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ConcatItem {
    pub(crate) given: NodeId,
    pub(crate) whole: NodeId,
    pub(crate) elems: NodeId,
}

/// One call that filled an index copy, for one receiver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IndexCopySrc {
    /// `start` `None`: no argument, relative start 0.
    Slice {
        recv: Tok,
        elems: NodeId,
        start: Option<NodeId>,
    },
    /// The receiver first.
    Concat { items: Vec<ConcatItem> },
}

pub(crate) mod sabotage {
    /// The rules are off: a copy's index holds any element.
    pub(crate) const OFF: u8 = 1;
    /// Slot `i` takes the position after its own.
    pub(crate) const NEXT: u8 = 2;
    /// An Array argument of `concat` is never an element itself.
    pub(crate) const SPREADS: u8 = 3;
}

impl Model {
    /// `out` is filled by `src` (monotone: sources only grow).
    pub(crate) fn index_copy_from(&mut self, out: Tok, src: IndexCopySrc) {
        let list = self.index_copies.entry(out).or_default();
        if list.contains(&src) {
            return;
        }
        let at = list.len() as u32;
        list.push(src);
        let slots: Vec<u32> = self
            .field_keys
            .get(&out)
            .map(|ks| ks.iter().filter_map(|&a| self.index_slot_atom(a)).collect())
            .unwrap_or_default();
        for i in slots {
            self.index_copy_slot(out, at, i);
        }
    }

    /// Index slot `i` of `t` was born: every source of `t` gives it its value.
    pub(crate) fn index_copy_slot_born(&mut self, t: Tok, i: u32) {
        let n = self.index_copies.get(&t).map_or(0, |l| l.len() as u32);
        for at in 0..n {
            self.index_copy_slot(t, at, i);
        }
    }

    fn index_copy_slot(&mut self, out: Tok, at: u32, i: u32) {
        if let IndexCopySrc::Slice {
            recv,
            elems,
            start: None,
        } = self.index_copies[&out][at as usize]
        {
            // A source without a slot for every index waits: whether index
            // `i` is past its end depends on its length.
            if self.is_index_born(recv) {
                let s = self.index_slot(out, i);
                self.index_copy_read(recv, i, 0, elems, s);
                return;
            }
        }
        self.index_copy_open.push((out, at, i));
    }

    /// Index `skip + i` of array `t` flows into `dst`: its slot, and what
    /// the chain holds under a number (`plain_key`), as the program's own
    /// read of a constant index; `elems` when `t` has no such slot, unless
    /// `t` is an Array never that long (`solve/arr_len.rs`: the interval of
    /// its length, which only widens, so only `settle_index_copies` asks).
    fn index_copy_read(&mut self, t: Tok, i: u32, skip: u32, elems: NodeId, dst: NodeId) {
        let Some(mut k) = i.checked_add(skip) else {
            self.edge(elems, dst);
            return;
        };
        if self.index_copy_sabotage == sabotage::NEXT {
            k += 1;
        }
        let a = self.internal_atom(&format!("[[Index{k}]]"));
        let slot = match self.fields.get(&(t, a)) {
            Some(&s) => Some(s),
            None if skip == 0 && self.is_index_born(t) => Some(self.index_slot(t, k)),
            None => None,
        };
        match slot {
            Some(slot) => self.edge(slot, dst),
            None => {
                let past_end = self.is_arr(t) && {
                    let n = self.arr_len(t);
                    let iv = self.nodes[n as usize].range;
                    !iv.is_top() && !iv.is_empty() && k as i64 >= iv.hi
                };
                if !past_end {
                    self.edge(elems, dst);
                    return;
                }
            }
        }
        let chain = match self.index_copy_chain.get(&t) {
            Some(&n) => n,
            None => {
                let n = self.per_token_nodes(|m| m.node_l("index-copy-chain"));
                self.index_copy_chain.insert(t, n);
                let region = self.thrown;
                self.plain_key(t, ChainAct::Load(n, region));
                n
            }
        };
        self.edge(chain, dst);
    }

    /// Every index of `t` has a slot of its own once it is asked for: a rest
    /// array, an exact `arguments` object, an index copy.
    pub(crate) fn is_index_born(&self, t: Tok) -> bool {
        self.is_index_exact(t) || self.index_copies.contains_key(&t)
    }

    /// The relative start `slice` computes from argument node `n` when it is
    /// one index: ToIntegerOrInfinity (7.1.5) of `undefined` is 0.
    fn slice_start(&self, n: NodeId) -> Option<u32> {
        let nd = &self.nodes[n as usize];
        if !nd.pts.is_empty() || nd.prim == 0 || nd.prim & !(prim::NUM | prim::UNDEF) != 0 {
            return None;
        }
        if nd.prim & prim::NUM == 0 {
            return Some(0);
        }
        let (lo, hi) = (nd.range.lo, nd.range.hi);
        if nd.range.is_top() || lo != hi || (nd.prim & prim::UNDEF != 0 && lo != 0) {
            return None;
        }
        u32::try_from(lo).ok()
    }

    /// 23.1.3.2.1 IsConcatSpreadable is true of Array `t`: its
    /// `@@isConcatSpreadable` reads `undefined`. `t` is in no code outside the
    /// program (not escaped, not HARD), has no own property under that
    /// symbol or a computed key, keeps the chain it was born with, and no
    /// write onto a builtin prototype or ⊤ may define the symbol there.
    pub(crate) fn concat_spreads(&self, t: Tok) -> bool {
        if t == TOP || !self.is_arr(t) || self.is_escaped(t) || self.hard.contains_key(&t) {
            return false;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        if self.foreign.contains_key(&tm) || self.any_key_written(t) {
            return false;
        }
        let key = self
            .atom_index
            .get(crate::builtins::WK_CONCAT_SPREADABLE)
            .copied();
        let named = |a: Atom| Some(a) == key || self.atoms[a as usize] == crate::STAR_KEY;
        if key.is_some_and(|a| self.fields.get(&(t, a)).is_some_and(|&f| self.node_held(f)))
            || self
                .accessor_keys
                .get(&t)
                .is_some_and(|ks| ks.iter().any(|&a| named(a)))
        {
            return false;
        }
        let born_chain = self.proto_node.get(&t).is_none_or(|&pn| {
            let nd = &self.nodes[pn as usize];
            nd.prim == 0 && nd.pts.to_sorted().iter().all(|&p| self.collapsed_end(t, p))
        });
        born_chain
            && !self.native_writes.keys().any(|&(on, k)| {
                (on == TOP || matches!(self.toks[on as usize], TokKind::ObjectProto))
                    && k.is_none_or(|a| named(a) || self.atoms[a as usize] == "__proto__")
            })
    }

    /// How many indices a `concat` item fills: an interval over all of its
    /// values.
    fn concat_count(&mut self, item: ConcatItem) -> (i64, i64) {
        const ANY: (i64, i64) = (0, i64::MAX);
        let nd = &self.nodes[item.given as usize];
        let mut out = (nd.prim != 0).then_some((1, 1));
        for t in nd.pts.to_sorted() {
            if !self.concat_spreads(t) {
                return ANY;
            }
            let n = self.arr_len(t);
            let iv = self.nodes[n as usize].range;
            let (lo, hi) = match iv.is_top() || iv.is_empty() {
                true => ANY,
                false => (iv.lo.max(0), iv.hi),
            };
            out = Some(out.map_or((lo, hi), |(l, h)| (l.min(lo), h.max(hi))));
        }
        // An item no value reached yet: any number of indices.
        out.unwrap_or(ANY)
    }

    /// Once the worklist is empty: give each waiting slot what the start,
    /// the lengths and the spreadability allow now. A slot that took every
    /// value of its source waits no longer.
    pub(crate) fn settle_index_copies(&mut self) -> bool {
        if self.index_copy_open.is_empty() {
            return false;
        }
        // A slot born here waits too: it is looked at in the same round (it
        // may put nothing on the worklist, which would end the solve).
        let mut open = std::mem::take(&mut self.index_copy_open);
        let mut kept = Vec::with_capacity(open.len());
        while let Some((out, at, i)) = open.pop() {
            let slot = self.index_slot(out, i);
            let full = match self.index_copies[&out][at as usize].clone() {
                IndexCopySrc::Slice { recv, elems, start } => {
                    match start.map_or(Some(0), |n| self.slice_start(n)) {
                        Some(skip) => {
                            self.index_copy_read(recv, i, skip, elems, slot);
                            false
                        }
                        None => {
                            self.edge(elems, slot);
                            true
                        }
                    }
                }
                IndexCopySrc::Concat { items } => self.concat_slot(&items, i, slot),
            };
            if !full {
                kept.push((out, at, i));
            }
            open.append(&mut self.index_copy_open);
        }
        // `pop` took them last first: the next round's order is this one's.
        kept.reverse();
        self.index_copy_open = kept;
        !self.wl.is_empty()
    }

    /// Index `i` of a `concat` of `items` flows into `slot`; true when it
    /// holds every value of every item.
    fn concat_slot(&mut self, items: &[ConcatItem], i: u32, slot: NodeId) -> bool {
        let at = i as i64;
        let (mut lo, mut hi) = (0i64, 0i64);
        let mut full = true;
        for &item in items {
            if lo > at {
                return false;
            }
            if at <= hi {
                self.edge(item.whole, slot);
            } else {
                full = false;
            }
            if lo == hi {
                full = false;
                let k = (at - lo) as u32;
                for t in self.nodes[item.given as usize].pts.to_sorted() {
                    if t == TOP || !self.is_arr(t) {
                        self.edge(item.elems, slot);
                    } else {
                        let elems = self.field_any(t);
                        self.index_copy_read(t, k, 0, elems, slot);
                    }
                }
            } else {
                self.edge(item.elems, slot);
            }
            let (l, h) = self.concat_count(item);
            lo = lo.saturating_add(l);
            hi = hi.saturating_add(h);
        }
        full
    }
}
