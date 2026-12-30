//! Construction-phase writers and element stores.

use crate::r#gen::run_own::Own;
use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::Expr;

/// Whose store it is: the template its constructor builds, and a birth's own.
pub(crate) struct StoreOwner {
    pub(crate) owner: Option<TmplId>,
    pub(crate) birth: bool,
}

/// The operands of a store.
pub(super) struct StoreParts {
    pub(super) recv: NodeId,
    pub(super) key: Key,
    pub(super) src: NodeId,
    pub(super) desc: String,
}

/// What the construction phase knows of a store.
pub(super) struct PhasedOwner {
    pub(super) owner: Option<TmplId>,
    pub(super) key_value: Option<NodeId>,
    pub(super) run_own: RunOwn,
}

impl<'a> Gen<'a> {
    /// Is this store a construction-phase writer of the current ctor?
    pub(crate) fn phase_owner(&self, fx: &Fx, e: &Expr, object: &Expr) -> Option<TmplId> {
        let tm = fx.ctor_of?;
        if !matches!(object, Expr::This) {
            return None;
        }
        let ph = self.ctor_phase.get(&tm)?;
        if ph.parent_leaks {
            return None;
        }
        ph.phase_stores
            .contains(&(e as *const Expr as usize))
            .then_some(tm)
    }

    pub(crate) fn store(
        &mut self,
        fx: &Fx,
        recv: NodeId,
        key: Key,
        src: NodeId,
        desc: String,
        StoreOwner { owner, birth }: StoreOwner,
    ) -> SiteId {
        let site = self.store_site(fx.module, fx.f, desc, owner, birth);
        self.m.cons(
            recv,
            Cons::Store {
                key,
                src,
                site,
                region: self.region(),
            },
        );
        site
    }

    /// A store whose site may be a construction-phase writer of `new f()`
    /// (`mark_fn_phase`). The phase is set before the constraint exists:
    /// generation solves online, so a `Store` already applies to what `recv`
    /// holds, and a site marked afterwards would also count as a
    /// post-construction writer of those instances.
    pub(super) fn store_phased(
        &mut self,
        fx: &Fx,
        e: &Expr,
        object: &Expr,
        StoreParts {
            recv,
            key,
            src,
            desc,
        }: StoreParts,
        PhasedOwner {
            owner,
            key_value,
            run_own,
        }: PhasedOwner,
    ) -> SiteId {
        let site = self.store_site(fx.module, fx.f, desc, owner, false);
        // The key node is on the site before its constraint exists: the
        // solve is online, so the store may fire inside `cons`.
        self.m.stores[site as usize].key_value = key_value;
        self.m.stores[site as usize].run_own = run_own;
        self.mark_fn_phase(fx, e, object, site);
        self.m.cons(
            recv,
            Cons::Store {
                key,
                src,
                site,
                region: self.region(),
            },
        );
        site
    }

    /// R-RUN-OWN: was the object `recv` evaluates to in this body born in
    /// the same run of it?
    pub(super) fn run_own(&self, fx: &Fx, recv: &Expr) -> RunOwn {
        if !self.run_own_fns.contains(&fx.f) {
            return RunOwn::No;
        }
        match self.run_own[fx.module as usize].of(recv) {
            Some(Own::Run { .. }) => RunOwn::Run,
            Some(Own::Kept(class, key)) => {
                let tm = self.mods[fx.module as usize].classes.get(&class);
                match (tm, self.m.atom_index.get(&key)) {
                    (Some(&tm), Some(&key)) => RunOwn::Kept(tm, key),
                    _ => RunOwn::No,
                }
            }
            None => RunOwn::No,
        }
    }

    /// Element stores have no construction phase.
    pub(crate) fn store_elem(
        &mut self,
        fx: &Fx,
        recv: NodeId,
        key: Key,
        key_value: NodeId,
        src: NodeId,
        desc: &str,
    ) -> SiteId {
        let site = self.store_site(fx.module, fx.f, desc.into(), None, false);
        self.m.stores[site as usize].key_value = Some(key_value);
        match key {
            Key::Named(_) => self.m.cons(
                recv,
                Cons::Store {
                    key,
                    src,
                    site,
                    region: self.region(),
                },
            ),
            // The key's values decide: an index or any key (`StoreIndexed`).
            Key::Any(shape) => self.m.cons(
                key_value,
                Cons::StoreIndexed {
                    o: recv,
                    src,
                    site,
                    shape,
                    region: self.region(),
                },
            ),
        }
        site
    }

    /// A `this.k = v` store in a function `new` may call, before `this`
    /// leaks: a birth writer of `new f()` instances.
    pub(super) fn mark_fn_phase(&mut self, fx: &Fx, e: &Expr, object: &Expr, site: SiteId) {
        if !fx.fn_ctor || !matches!(object, Expr::This) {
            return;
        }
        if self
            .fn_phase
            .get(&fx.f)
            .is_some_and(|ph| ph.phase_stores.contains(&(e as *const Expr as usize)))
        {
            self.m.stores[site as usize].ctor_fn = Some(fx.f);
        }
    }
}
