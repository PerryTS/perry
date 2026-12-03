//! Store sites: construction-phase writers, rooted and element stores.

use crate::model::*;
use crate::r#gen::{Fx, Gen};
use perry_hir::Expr;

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
        owner: Option<TmplId>,
        birth: bool,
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
    #[allow(clippy::too_many_arguments)]
    pub(super) fn store_phased(
        &mut self,
        fx: &Fx,
        e: &Expr,
        object: &Expr,
        recv: NodeId,
        key: Key,
        src: NodeId,
        desc: String,
        owner: Option<TmplId>,
        key_value: Option<NodeId>,
    ) -> SiteId {
        let site = self.store_site(fx.module, fx.f, desc, owner, false);
        // The key node is on the site before its constraint exists: the
        // solve is online, so the store may fire inside `cons`.
        self.m.stores[site as usize].key_value = key_value;
        self.mark_fn_phase(fx, e, object, site);
        self.mark_rooted(e, site);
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

    /// DECISIONS 149b: a receiver-rooted store's site says so before its
    /// constraint exists (generation solves online).
    pub(super) fn mark_rooted(&mut self, e: &Expr, site: SiteId) {
        if let Some(&deep) = self.rooted_stores.get(&(e as *const Expr as usize)) {
            self.m.stores[site as usize].rooted = true;
            self.m.stores[site as usize].deep = deep;
        }
    }

    /// An element store (`o[k] = v`): no construction phase, maybe rooted.
    pub(super) fn store_elem(
        &mut self,
        fx: &Fx,
        e: &Expr,
        recv: NodeId,
        key: Key,
        key_value: NodeId,
        src: NodeId,
        desc: &str,
    ) -> SiteId {
        let site = self.store_site(fx.module, fx.f, desc.into(), None, false);
        self.m.stores[site as usize].key_value = Some(key_value);
        self.mark_rooted(e, site);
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
