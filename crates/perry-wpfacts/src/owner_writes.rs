//! Which templates a real store wrote a key other than an element of
//! ([`OwnerWrites::written`]), each answered once per pass.
//!
//! The answer is a pure function of the model: it walks every computed-key
//! writer of the template, and a pass over a big program asks it of the same
//! template for each binding, field and site that holds one of its objects.
//! The memo borrows the model, so nothing can change the model while an
//! answer is remembered: a pass that writes to the model has to drop it
//! first, and the next one starts from an empty memo.

use crate::model::{Model, SiteId, TmplId, prim};
use crate::pts::FxHashMap;
use std::cell::RefCell;

pub(crate) struct OwnerWrites<'m> {
    model: &'m Model,
    known: RefCell<FxHashMap<TmplId, bool>>,
}

impl<'m> OwnerWrites<'m> {
    pub(crate) fn new(model: &'m Model) -> Self {
        OwnerWrites {
            model,
            known: RefCell::default(),
        }
    }

    /// The model the answers are about.
    pub(crate) fn model(&self) -> &'m Model {
        self.model
    }

    /// Only real stores revoke the metadata contract. Native reads may seed
    /// primitive values on field observation nodes; that is not a program
    /// write.
    pub(crate) fn written(&self, tm: TmplId) -> bool {
        if let Some(&w) = self.known.borrow().get(&tm) {
            return w;
        }
        let writers = self.model.any_writers.get(&tm);
        self.model
            .charge_derive(1 + writers.map_or(0, |w| w.ctor.len() + w.post.len()));
        let w = metadata_written(self.model, tm);
        self.known.borrow_mut().insert(tm, w);
        w
    }
}

fn metadata_written(m: &Model, tm: TmplId) -> bool {
    m.tmpls.get(tm as usize).is_some_and(|t| t.named_writes)
        || m.any_writers.get(&tm).is_some_and(|w| {
            w.ctor
                .iter()
                .chain(w.post.iter().map(|(s, _)| s))
                .any(|&s| !element_store(m, tm, s))
        })
}

/// Every key store `site` writes on template `tm` is an element's.
fn element_store(m: &Model, tm: TmplId, site: SiteId) -> bool {
    // A fill push (`push_fills`) stores an element, nothing else.
    m.push_fill_sites.contains_key(&site)
        // Rule R-SEAL-NAME: every application of the site on the template
        // was under a number-only key (rule NUMAPP, `any_writer_objs` bit 8
        // clear). The `undefined`, `null` and Boolean members of its key are
        // named stores of their own (`apply_indexed`), judged by name
        // (`Model::seal_name`).
        || m.any_writer_objs.get(&(tm, site)).is_some_and(|&b| b & 8 == 0)
        || m.stores[site as usize].key_value.is_some_and(|n| {
            let n = &m.nodes[n as usize];
            n.prim == prim::NUM && n.pts.is_empty()
        })
}
