//! Which value goes into which stack slot before which call: the computation of
//! [`super`] on a body reduced to blocks, definitions and uses.

/// A value's number in the body.
pub(super) type Value = u32;

/// Marks a value or a block that is not there.
const NONE: u32 = u32::MAX;

#[derive(Default)]
pub(super) struct Inst {
    pub def: Option<Value>,
    pub uses: Vec<Value>,
    /// A call that may run a collection.
    pub collects: bool,
    /// A collecting call whose callee does not store what it was passed: the
    /// uses stay in their slots until it returns.
    pub holds: bool,
}

#[derive(Default)]
pub(super) struct Block {
    pub succs: Vec<u32>,
    pub phis: Vec<Value>,
    pub insts: Vec<Inst>,
    /// What the phis of the successors read when control comes from here.
    pub edge_uses: Vec<Value>,
}

/// A function in SSA form; block 0 is its entry.
#[derive(Default)]
pub(super) struct Body {
    pub blocks: Vec<Block>,
    /// Values that exist at the entry.
    pub params: Vec<Value>,
    /// Slots each value takes.
    pub width: Vec<u32>,
}

/// What is written before one call.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Site {
    pub block: u32,
    pub inst: u32,
    /// A value and its first slot.
    pub stores: Vec<(Value, u32)>,
    /// Slots that hold no live value any more, ascending.
    pub clears: Vec<u32>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Plan {
    pub slots: u32,
    pub sites: Vec<Site>,
}

/// Slot contents along a path, beside the number of the value held.
const UNREACHED: u32 = u32::MAX;
const UNKNOWN: u32 = u32::MAX - 1;
const ZERO: u32 = u32::MAX - 2;

/// Above this many slot states the contents are followed inside a block only.
const MAX_STATES: usize = 1 << 26;

struct Liveness {
    /// Blocks in reverse post-order from the entry.
    order: Vec<u32>,
    live_in: Vec<Vec<Value>>,
    /// Per block, the collecting calls with the values each needs stored: those
    /// live across it, and its own operands where it holds them.
    calls: Vec<Vec<(u32, Vec<Value>)>>,
    /// Per block, `(instruction, value)` of every last use, ascending.
    ends: Vec<Vec<(u32, Value)>>,
}

fn reverse_post_order(body: &Body) -> Vec<u32> {
    let mut seen = vec![false; body.blocks.len()];
    let mut order = Vec::new();
    let mut stack = vec![(0u32, 0usize)];
    seen[0] = true;
    while let Some((block, next)) = stack.pop() {
        match body.blocks[block as usize].succs.get(next) {
            Some(&succ) => {
                stack.push((block, next + 1));
                if !std::mem::replace(&mut seen[succ as usize], true) {
                    stack.push((succ, 0));
                }
            }
            None => order.push(block),
        }
    }
    order.reverse();
    order
}

/// Block by block, the values live at its start: each value is followed from
/// its uses back to its definition.
fn live_in(body: &Body, order: &[u32]) -> Vec<Vec<Value>> {
    let blocks = body.blocks.len();
    let mut home = vec![NONE; body.width.len()];
    for &v in &body.params {
        home[v as usize] = 0;
    }
    let mut preds = vec![Vec::new(); blocks];
    let mut readers: Vec<Vec<u32>> = vec![Vec::new(); body.width.len()];
    for &b in order {
        let block = &body.blocks[b as usize];
        for &s in &block.succs {
            preds[s as usize].push(b);
        }
        let defs = block.insts.iter().filter_map(|i| i.def);
        for v in block.phis.iter().copied().chain(defs) {
            home[v as usize] = b;
        }
        let uses = block.insts.iter().flat_map(|i| &i.uses);
        for &v in uses.chain(&block.edge_uses) {
            if readers[v as usize].last() != Some(&b) {
                readers[v as usize].push(b);
            }
        }
    }
    let is_param = {
        let mut is = vec![false; body.width.len()];
        body.params.iter().for_each(|&v| is[v as usize] = true);
        is
    };
    let mut live: Vec<Vec<Value>> = vec![Vec::new(); blocks];
    let mut work = Vec::new();
    for v in 0..body.width.len() {
        // A parameter is live into the entry block; it has no definition there.
        let home = if is_param[v] { NONE } else { home[v] };
        work.extend(readers[v].iter().copied().filter(|&b| b != home));
        while let Some(b) = work.pop() {
            if live[b as usize].last() == Some(&(v as Value)) {
                continue;
            }
            live[b as usize].push(v as Value);
            work.extend(preds[b as usize].iter().copied().filter(|&p| p != home));
        }
    }
    live
}

/// A set of values with constant-time membership and a list to copy.
struct Set {
    at: Vec<u32>,
    list: Vec<Value>,
}

impl Set {
    fn new(values: usize) -> Self {
        Set {
            at: vec![NONE; values],
            list: Vec::new(),
        }
    }
    /// Whether `v` was not in the set.
    fn insert(&mut self, v: Value) -> bool {
        if self.at[v as usize] != NONE {
            return false;
        }
        self.at[v as usize] = self.list.len() as u32;
        self.list.push(v);
        true
    }
    fn remove(&mut self, v: Value) {
        let at = std::mem::replace(&mut self.at[v as usize], NONE);
        if at != NONE {
            self.list.swap_remove(at as usize);
            if let Some(&moved) = self.list.get(at as usize) {
                self.at[moved as usize] = at;
            }
        }
    }
    fn clear(&mut self) {
        for v in self.list.drain(..) {
            self.at[v as usize] = NONE;
        }
    }
}

fn liveness(body: &Body) -> Liveness {
    let order = reverse_post_order(body);
    let live_in = live_in(body, &order);
    let mut calls = vec![Vec::new(); body.blocks.len()];
    let mut ends = vec![Vec::new(); body.blocks.len()];
    let mut live = Set::new(body.width.len());
    for &b in &order {
        let block = &body.blocks[b as usize];
        live.clear();
        let after = block.succs.iter().flat_map(|&s| &live_in[s as usize]);
        for &v in after.chain(&block.edge_uses) {
            live.insert(v);
        }
        for (i, inst) in block.insts.iter().enumerate().rev() {
            if let Some(v) = inst.def {
                live.remove(v);
            }
            if inst.collects {
                let mut across = live.list.clone();
                if inst.holds {
                    across.extend(&inst.uses);
                }
                across.sort_unstable();
                across.dedup();
                calls[b as usize].push((i as u32, across));
            }
            for &v in &inst.uses {
                if live.insert(v) {
                    ends[b as usize].push((i as u32, v));
                }
            }
        }
        calls[b as usize].reverse();
        ends[b as usize].reverse();
    }
    Liveness {
        order,
        live_in,
        calls,
        ends,
    }
}

/// The first slot of every value that some collecting call needs stored. A
/// value is given its slot at its definition, blocks in an order in which a
/// definition comes before all it dominates: what is live there has its slot
/// already, so two values that are ever live together never share one. The
/// operands of one call are live together in front of it.
fn assign(body: &Body, live: &Liveness) -> (Vec<u32>, u32) {
    let mut wanted = vec![false; body.width.len()];
    for (_, across) in live.calls.iter().flatten() {
        across.iter().for_each(|&v| wanted[v as usize] = true);
    }
    let mut slot = vec![NONE; body.width.len()];
    let mut slots = 0u32;
    let mut taken: Vec<bool> = Vec::new();
    let mut give = |v: Value, slot: &mut Vec<u32>, taken: &mut Vec<bool>| {
        if !wanted[v as usize] {
            return;
        }
        let width = body.width[v as usize] as usize;
        let mut first = 0;
        while let Some(busy) = (first..first + width)
            .rev()
            .find(|&s| taken.get(s) == Some(&true))
        {
            first = busy + 1;
        }
        if taken.len() < first + width {
            taken.resize(first + width, false);
        }
        taken[first..first + width].fill(true);
        slots = slots.max((first + width) as u32);
        slot[v as usize] = first as u32;
    };
    let mark = |v: Value, slot: &[u32], taken: &mut Vec<bool>, to: bool| {
        let first = slot[v as usize];
        if first != NONE {
            let (first, width) = (first as usize, body.width[v as usize] as usize);
            if taken.len() < first + width {
                taken.resize(first + width, false);
            }
            taken[first..first + width].fill(to);
        }
    };
    for &b in &live.order {
        let block = &body.blocks[b as usize];
        taken.clear();
        if b == 0 {
            for &v in &body.params {
                give(v, &mut slot, &mut taken);
            }
        }
        for &v in &live.live_in[b as usize] {
            mark(v, &slot, &mut taken, true);
        }
        for &v in &block.phis {
            give(v, &mut slot, &mut taken);
        }
        let mut ends = live.ends[b as usize].iter().peekable();
        for (i, inst) in block.insts.iter().enumerate() {
            while let Some(&(_, v)) = ends.next_if(|(at, _)| *at == i as u32) {
                mark(v, &slot, &mut taken, false);
            }
            if let Some(v) = inst.def {
                give(v, &mut slot, &mut taken);
            }
        }
    }
    (slot, slots)
}

/// Carry the slot contents `state` through block `b`, telling `site` what each
/// collecting call lacks.
///
/// A slot is known to hold `v` only where every path from the entry stored it,
/// so never at the definition of `v`, which the first arrival reaches without.
/// A value defined anew in a loop is therefore stored anew.
fn through(
    body: &Body,
    live: &Liveness,
    slot: &[u32],
    b: u32,
    state: &mut [u32],
    site: &mut dyn FnMut(Site),
) {
    let block = &body.blocks[b as usize];
    let range = |v: Value| {
        let first = slot[v as usize] as usize;
        first..first + body.width[v as usize] as usize
    };
    let mut calls = live.calls[b as usize].iter().peekable();
    let mut wanted = vec![false; state.len()];
    for i in 0..block.insts.len() {
        if let Some((_, across)) = calls.next_if(|(at, _)| *at == i as u32) {
            let mut stores = Vec::new();
            wanted.fill(false);
            for &v in across {
                wanted[range(v)].fill(true);
                if state[range(v)].iter().any(|&held| held != v) {
                    state[range(v)].fill(v);
                    stores.push((v, slot[v as usize]));
                }
            }
            let mut clears = Vec::new();
            for (s, held) in state.iter_mut().enumerate() {
                if !wanted[s] && *held != ZERO {
                    *held = ZERO;
                    clears.push(s as u32);
                }
            }
            if !stores.is_empty() || !clears.is_empty() {
                site(Site {
                    block: b,
                    inst: i as u32,
                    stores,
                    clears,
                });
            }
        }
    }
}

/// The stores of `body`. Before every collecting call each slot holds the live
/// value that owns it, or zero.
pub(super) fn plan(body: &Body) -> Plan {
    let live = liveness(body);
    let (slot, slots) = assign(body, &live);
    let mut plan = Plan {
        slots,
        sites: Vec::new(),
    };
    if slots == 0 {
        return plan;
    }
    let width = slots as usize;
    let mut state = vec![UNKNOWN; width];
    if body.blocks.len().saturating_mul(width) > MAX_STATES {
        for &b in &live.order {
            state.fill(UNKNOWN);
            through(body, &live, &slot, b, &mut state, &mut |s| {
                plan.sites.push(s)
            });
        }
        return plan;
    }
    // Contents at each block's start: the greatest fixed point.
    let mut starts = vec![UNREACHED; body.blocks.len() * width];
    starts[..width].fill(UNKNOWN);
    let mut changed = true;
    while changed {
        changed = false;
        for &b in &live.order {
            let at = b as usize * width;
            state.copy_from_slice(&starts[at..at + width]);
            through(body, &live, &slot, b, &mut state, &mut |_| {});
            for &s in &body.blocks[b as usize].succs {
                let at = s as usize * width;
                for (start, &end) in starts[at..at + width].iter_mut().zip(&state) {
                    let met = if *start == UNREACHED || *start == end {
                        end
                    } else {
                        UNKNOWN
                    };
                    changed |= met != *start;
                    *start = met;
                }
            }
        }
    }
    for &b in &live.order {
        let at = b as usize * width;
        state.copy_from_slice(&starts[at..at + width]);
        through(body, &live, &slot, b, &mut state, &mut |s| {
            plan.sites.push(s)
        });
    }
    plan
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
