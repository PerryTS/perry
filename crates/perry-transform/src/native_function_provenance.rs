//! Exact transformation edges resolved from original lexical HIR origins.
use perry_hir::types::FuncId;
use perry_hir::{Module, NativeFunctionTransform};
use std::cell::RefCell;
thread_local! { static EDGES: RefCell<Option<Vec<(NativeFunctionTransform, FuncId, FuncId)>>> = const { RefCell::new(None) }; }
pub(crate) struct Session {
    finished: bool,
}
impl Session {
    pub(crate) fn start() -> Self {
        EDGES.with(|slot| {
            assert!(slot.borrow().is_none(), "nested provenance session");
            *slot.borrow_mut() = Some(Vec::new());
        });
        Self { finished: false }
    }
    pub(crate) fn finish(mut self, module: &mut Module) {
        let edges = EDGES.with(|slot| slot.borrow_mut().take().unwrap());
        self.finished = true;
        for &(_, _, child) in &edges {
            module.native_function_kinds.insert(child, 16);
        }
        loop {
            let mut changed = false;
            for &(kind, parent, child) in &edges {
                let Some(source) = module.native_function_sources.get(&parent) else {
                    continue;
                };
                let derived = source.derived(&module.name, parent, &module.name, child, kind);
                match module.native_function_sources.entry(child) {
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        slot.insert(derived);
                        changed = true;
                    }
                    std::collections::hash_map::Entry::Occupied(slot) => {
                        assert_eq!(slot.get(), &derived, "conflicting exact body lineage")
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if !self.finished {
            EDGES.with(|slot| {
                slot.borrow_mut().take();
            });
        }
    }
}
pub(crate) fn derive(kind: NativeFunctionTransform, parent: FuncId, child: FuncId) {
    assert_ne!(parent, child);
    EDGES.with(|slot| {
        if let Some(edges) = slot.borrow_mut().as_mut() {
            edges.push((kind, parent, child));
        }
    });
}
pub(crate) fn derive_range(
    kind: NativeFunctionTransform,
    parent: FuncId,
    first: FuncId,
    end: FuncId,
) {
    for child in first..end {
        derive(kind, parent, child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::{
        Expr, Function, FunctionSourceLocation, NativeFunctionSource, Stmt, types::Type,
    };
    fn source(line: u32) -> NativeFunctionSource {
        NativeFunctionSource {
            module: "original.mjs".into(),
            location: FunctionSourceLocation {
                start: line * 10,
                end: line * 10 + 8,
                line,
                column: 3,
                character_position: line * 10 - 1,
            },
            kind: 0,
            derivations: vec![],
        }
    }
    fn function(id: u32, is_async: bool, is_generator: bool) -> Function {
        Function {
            id,
            byte_offset: 0,
            name: format!("authored{id}"),
            type_params: vec![],
            params: vec![],
            return_type: Type::Any,
            body: vec![Stmt::Return(
                Some(if is_async && !is_generator {
                    Expr::Await(Box::new(Expr::Number(1.0)), 0)
                } else {
                    Expr::Yield {
                        value: Some(Box::new(Expr::Number(1.0))),
                        delegate: false,
                        byte_offset: 0,
                    }
                }),
                0,
            )],
            is_strict: true,
            is_async,
            is_generator,
            construct_only: false,
            is_exported: false,
            captures: vec![],
            decorators: vec![],
            was_plain_async: false,
            was_unrolled: false,
        }
    }

    #[test]
    fn native_lineage_exact_transitive_sources_and_unknown_parent_cleanup() {
        let mut m = Module::new("original.mjs");
        m.native_function_sources.insert(1, source(7));
        {
            let _aborted = Session::start();
            derive(NativeFunctionTransform::Async, 1, 99);
        }
        let session = Session::start();
        derive(NativeFunctionTransform::Generator, 3, 4);
        derive(NativeFunctionTransform::Async, 1, 3);
        derive(NativeFunctionTransform::Generator, 2, 5);
        session.finish(&mut m);
        let child = &m.native_function_sources[&4];
        assert_eq!(child.location, source(7).location);
        assert_eq!(child.derivations.len(), 2);
        assert_eq!(child.derivations[0].parent, 1);
        assert_eq!(child.derivations[1].parent, 3);
        assert!(!m.native_function_sources.contains_key(&5));
        assert!(!m.native_function_sources.contains_key(&99));
        assert_eq!(m.native_function_kinds[&5], 16);
    }
    #[test]
    #[should_panic(expected = "conflicting exact body lineage")]
    fn native_lineage_conflicting_parents_fail_closed() {
        let mut m = Module::new("original.mjs");
        m.native_function_sources.insert(1, source(7));
        m.native_function_sources.insert(2, source(8));
        let session = Session::start();
        derive(NativeFunctionTransform::Generator, 1, 3);
        derive(NativeFunctionTransform::Generator, 2, 3);
        session.finish(&mut m);
    }
    #[test]
    fn native_lineage_actual_named_async_and_generators_keep_original_definition() {
        for (a, g) in [(true, false), (false, true), (true, true)] {
            let mut m = Module::new("original.mjs");
            m.functions.push(function(1, a, g));
            m.native_function_sources.insert(1, source(11));
            crate::transform_async_to_generator(&mut m);
            crate::transform_generators(&mut m);
            assert!(
                m.native_function_sources.len() > 1,
                "no helpers for {a}/{g}"
            );
            for (&id, origin) in &m.native_function_sources {
                assert_eq!(origin.location, source(11).location);
                assert_eq!(origin.module, "original.mjs");
                if id != 1 {
                    assert!(!origin.derivations.is_empty());
                    assert!(origin.kind & 16 != 0);
                }
            }
        }
    }
    #[test]
    fn native_lineage_actual_missing_metadata_stays_absent() {
        let mut m = Module::new("unknown");
        m.functions.push(function(1, true, false));
        crate::transform_async_to_generator(&mut m);
        crate::transform_generators(&mut m);
        assert!(m.native_function_sources.is_empty());
    }
    #[test]
    fn native_lineage_nested_closures_keep_distinct_exact_definitions() {
        for generator in [false, true] {
            let mut m = Module::new("original.mjs");
            let inner = function(2, !generator, generator);
            let closure = Expr::Closure {
                func_id: 2,
                byte_offset: 0,
                params: vec![],
                type_params: vec![],
                return_type: Type::Any,
                body: inner.body,
                captures: vec![],
                mutable_captures: vec![],
                captures_this: false,
                captures_new_target: false,
                enclosing_class: None,
                is_arrow: !generator,
                is_async: !generator,
                is_generator: generator,
                is_strict: true,
                construct_only: false,
            };
            let mut outer = function(1, true, false);
            outer.body.insert(0, Stmt::Expr(closure));
            m.functions.push(outer);
            m.native_function_sources.insert(1, source(10));
            m.native_function_sources.insert(2, source(20));
            crate::transform_async_to_generator(&mut m);
            crate::transform_generators(&mut m);
            assert!(
                m.native_function_sources
                    .iter()
                    .any(|(&id, s)| id > 2 && s.location == source(10).location)
            );
            assert!(
                m.native_function_sources
                    .iter()
                    .any(|(&id, s)| id > 2 && s.location == source(20).location)
            );
            assert_eq!(m.native_function_sources[&2].location, source(20).location);
        }
    }
}
