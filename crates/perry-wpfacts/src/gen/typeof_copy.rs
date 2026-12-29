//! Rule TYPEOF-LOCAL: a test of a local that holds `typeof v` narrows `v`
//! as the test of `typeof v` does (`let t = typeof v; if (t === "number")`,
//! `switch (t)`).
//!
//! A read of `t` is such a copy where, on every path of the body to it, the
//! last def of `t` is one `t = typeof v`, and the last def of `v` is the one
//! that `typeof` read. The def of `v` then dominates the def of `t`, and that
//! one the read, so no pass of a loop writes `v` between the two: `typeof v`
//! at the read is the String `t` holds (ECMA-262 13.5.3). Both are locals
//! only the body's own text can write (`ModuleElig::eligible`).

use super::*;

#[derive(Default)]
pub(super) struct TypeofCopies {
    /// Each `t = typeof v`.
    defs: Vec<TypeofDef>,
    /// Each read of a `t` that a def of `defs` may reach.
    reads: Vec<(Site, ValId, usize, At)>,
}

struct TypeofDef {
    t: Local,
    t_val: ValId,
    v: Local,
    v_val: ValId,
    v_read: Site,
}

/// The state of a local at a point of a block.
#[derive(Clone, Copy)]
enum At {
    Val(ValId),
    /// What the preds of the block hand it.
    Entry(Blk),
}

impl Builder {
    /// The def of `t` just made stored the value of `init`.
    pub(super) fn typeof_copy_def(&mut self, t: Local, init: &Expr) {
        let Expr::TypeOf(o) = init else { return };
        let Expr::LocalGet(v) = o.as_ref() else {
            return;
        };
        let (Some(&(_, dt, t_val)), Some(&(v_read, _, v_val))) =
            (self.ssa.defs.last(), self.ssa.uses.last())
        else {
            return;
        };
        if dt == t && v_read == Site::expr(o) && *v != t {
            self.typeofs.defs.push(TypeofDef {
                t,
                t_val,
                v: *v,
                v_val,
                v_read,
            });
        }
    }

    /// A read of `t` at `site` sees `val`.
    pub(super) fn typeof_copy_use(&mut self, t: Local, site: Site, val: ValId) {
        for (i, d) in self.typeofs.defs.iter().enumerate() {
            if d.t == t {
                let v = match self.cur_defs.get(&(self.cur, d.v)) {
                    Some(&v) => At::Val(v),
                    None => At::Entry(self.cur),
                };
                self.typeofs.reads.push((site, val, i, v));
            }
        }
    }

    /// The reads that are copies, once every block has its preds.
    pub(super) fn typeof_copies(&self) -> FxHashMap<Site, (Local, Site)> {
        let of = &self.typeofs;
        of.reads
            .iter()
            .filter_map(|&(site, val, i, v)| {
                let d = &of.defs[i];
                (self.only(d.t, At::Val(val), d.t_val) && self.only(d.v, v, d.v_val))
                    .then_some((site, (d.v, d.v_read)))
            })
            .collect()
    }

    /// Every path back from `at` meets the value `want` of `l` before any
    /// other value of it.
    fn only(&self, l: Local, at: At, want: ValId) -> bool {
        let (mut vals, mut blocks) = (FxHashSet::default(), FxHashSet::default());
        let mut work = vec![at];
        while let Some(at) = work.pop() {
            match at {
                At::Val(v) if v == want || !vals.insert(v) => {}
                At::Val(v) => match self.ssa.phi_ops.get(&v) {
                    Some(ops) => work.extend(ops.iter().map(|&o| At::Val(o))),
                    None => return false,
                },
                At::Entry(b) if !blocks.insert(b) => {}
                At::Entry(b) => {
                    let preds = self.live_preds(b);
                    if preds.is_empty() {
                        return false;
                    }
                    work.extend(preds.into_iter().map(|p| match self.cur_defs.get(&(p, l)) {
                        Some(&v) => At::Val(v),
                        None => At::Entry(p),
                    }));
                }
            }
        }
        true
    }
}

/// A local and the web a read of it is in.
type LocalWeb = (Local, Option<u32>);

impl<'a> super::super::Gen<'a> {
    /// `e` (the test `cond`, or what another rule wrote for it) with each
    /// local of rule TYPEOF-LOCAL written as the `typeof v` it holds, and
    /// the web each `v` is read in. `None`: `cond` reads no such local.
    pub(crate) fn typeof_spelled(
        &mut self,
        mi: u32,
        cond: &Expr,
        e: &Expr,
    ) -> Option<(Expr, Vec<LocalWeb>)> {
        let f = self.webs.as_ref()?.stack.last()?;
        if f.mi != mi || f.bw.typeof_copies.is_empty() {
            return None;
        }
        fn reads(e: &Expr, out: &mut Vec<(Local, Site)>) {
            if let Expr::LocalGet(id) = e {
                out.push((*id, Site::expr(e)));
            }
            perry_hir::walker::walk_expr_children(e, &mut |c| reads(c, out));
        }
        let mut seen = Vec::new();
        reads(cond, &mut seen);
        // A `t` with a read that is no copy, or one of another `typeof`,
        // keeps all its reads.
        let mut of: FxHashMap<Local, Option<(Local, Site)>> = FxHashMap::default();
        for (id, site) in seen {
            let copy = f.bw.typeof_copies.get(&site).copied();
            let had = of.entry(id).or_insert(copy);
            if *had != copy {
                *had = None;
            }
        }
        of.retain(|_, c| c.is_some());
        if of.is_empty() {
            return None;
        }
        fn spell(e: &mut Expr, of: &FxHashMap<Local, Option<(Local, Site)>>) {
            if let Expr::LocalGet(t) = e {
                if let Some(Some((v, _))) = of.get(t) {
                    *e = Expr::TypeOf(Box::new(Expr::LocalGet(*v)));
                }
                return;
            }
            perry_hir::walker::walk_expr_children_mut(e, &mut |c| spell(c, of));
        }
        let mut spelled = e.clone();
        spell(&mut spelled, &of);
        let webs = of
            .into_values()
            .flatten()
            .map(|(v, read)| (v, self.web_of_use(mi, read, v)))
            .collect();
        Some((spelled, webs))
    }
}
