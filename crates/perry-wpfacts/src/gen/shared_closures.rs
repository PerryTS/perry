use super::*;
use perry_hir::Expr;

#[derive(Default)]
pub(crate) struct SharedClosures<'a> {
    bodies: Vec<FxHashMap<u32, &'a Expr>>,
}

impl<'a> Gen<'a> {
    pub(crate) fn index_emitted_closures(&mut self) {
        self.shared_closures.bodies = self
            .modules
            .iter()
            .enumerate()
            .map(|(mi, (_, module))| match self.unit_view(mi) {
                Some(v) => v.closure_bodies.clone(),
                None => perry_hir::emitted_closures(module).into_iter().collect(),
            })
            .collect();
    }

    pub(crate) fn emitted_closure(&self, mi: u32, id: u32) -> Option<&'a Expr> {
        self.shared_closures
            .bodies
            .get(mi as usize)?
            .get(&id)
            .copied()
    }

    /// A copied closure can run while the canonical creator stays inert.
    /// Register the capture destinations that span frames as shared cells
    /// before a creator can claim them. Its own rules still wait for it.
    pub(crate) fn register_shared_captures(&mut self, mi: u32) {
        if self.shared_closures.bodies[mi as usize].is_empty() {
            return;
        }
        self.walked(mi as usize).each_expr(&mut |e| {
            let Expr::Closure {
                func_id, captures, ..
            } = e
            else {
                return;
            };
            let Some(Expr::Closure {
                captures: canonical,
                ..
            }) = self.emitted_closure(mi, *func_id)
            else {
                return;
            };
            for (&src, &dst) in captures.iter().zip(canonical) {
                if src != dst {
                    self.local(mi, dst);
                }
            }
        });
    }

    /// Closure copies create values for one emitted body. Capture indices
    /// relate the creation frame's bindings to that body's lexical bindings.
    pub(crate) fn feed_closure_captures(&mut self, mi: u32, creation: &Expr, canonical: &Expr) {
        let (Expr::Closure { captures: from, .. }, Expr::Closure { captures: into, .. }) =
            (creation, canonical)
        else {
            unreachable!()
        };
        assert_eq!(
            from.len(),
            into.len(),
            "shared emitted closure capture layout changed"
        );
        for (&src, &dst) in from.iter().zip(into) {
            let src = self.local(mi, src);
            let dst = self.local(mi, dst);
            self.m.edge(src, dst);
        }
    }
}
