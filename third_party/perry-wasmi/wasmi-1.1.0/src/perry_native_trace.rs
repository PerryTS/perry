//! Opt-in, read-only resource graph enumeration for an embedding collector.
//!
//! No allocations, callbacks into Wasm, root guessing, or collection occurs here.
//! Invoke at quiescent boundaries, never while a Store is mutably borrowed by an
//! active Caller. Active VM references require entry-call custody in the embedder.
//! The embedder caches the resulting precise edges in ordinary managed owners;
//! these APIs must not be called from its collector against an active Store.
use crate::table::ElementSegment;
use crate::value::WithType;
use crate::{AsContext, ExternRef, Func, FuncEntity, Global, Instance, Memory, Ref, Table, Val};

/// Exact type-specific Store capability. No constructor accepts untyped bits.
#[derive(Clone, Copy, Debug)]
pub enum Resource {
    /// All instance-defined and imported resource edges, not only exports.
    Instance(Instance),
    /// A function; Wasm functions retain their originating instance.
    Func(Func),
    /// Table elements, with the table's actual reference type.
    Table(Table),
    /// Global value, with the global's actual value type.
    Global(Global),
    /// Linear memory, a resource leaf with separately accounted bytes.
    Memory(Memory),
    /// Passive or active element state; dropped segments expose no values.
    ElementSegment(ElementSegment),
    /// Opaque externref payload; the host interprets its own typed payload.
    ExternRef(ExternRef),
    /// Passive data bytes owned by an instance (no JS-reference edges).
    DataSegment(crate::memory::DataSegment),
}

/// Stable identity of a checked typed resource within the lifetime of its Store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceKey {
    pub(crate) kind: u8,
    pub(crate) store: usize,
    pub(crate) index: usize,
}

/// A direct precise edge. Host context tokens are opaque, not guessed pointers.
#[derive(Clone, Copy, Debug)]
pub enum Edge {
    /// A resource capability from the same actual Store.
    Resource(Resource),
    /// An explicitly associated host function context.
    HostContext(u64),
}

fn visit_value(value: Val, visit: &mut impl FnMut(Edge)) {
    match value {
        Val::FuncRef(Ref::Val(value)) => visit(Edge::Resource(Resource::Func(value))),
        Val::ExternRef(Ref::Val(value)) => visit(Edge::Resource(Resource::ExternRef(value))),
        _ => {} // Numbers and null are never interpreted as references.
    }
}

impl Resource {
    /// Returns a checked identity for cycle detection by the embedding walker.
    /// Panics if the supplied Store does not own the resource.
    pub fn key(self, ctx: impl AsContext) -> ResourceKey {
        let ctx = ctx.as_context();
        let inner = &ctx.store.inner;
        let (kind, (store, index)) = match self {
            Self::Instance(value) => (0, inner.perry_resource_key(value.as_inner())),
            Self::Func(value) => (1, inner.perry_resource_key(value.as_inner())),
            Self::Table(value) => (2, inner.perry_resource_key(value.as_inner())),
            Self::Global(value) => (3, inner.perry_resource_key(value.as_inner())),
            Self::Memory(value) => (4, inner.perry_resource_key(value.as_inner())),
            Self::ElementSegment(value) => (5, inner.perry_resource_key(value.as_inner())),
            Self::ExternRef(value) => (6, inner.perry_resource_key(value.as_inner())),
            Self::DataSegment(value) => (7, inner.perry_resource_key(value.as_inner())),
        };
        ResourceKey { kind, store, index }
    }

    /// Emits all direct edges without allocation or executing user code.
    /// The callback must only record native scratch/cached facts; it must not
    /// re-enter Wasm, mutate this Store, trigger managed GC, or call JavaScript.
    pub fn visit_edges(self, ctx: impl AsContext, mut visit: impl FnMut(Edge)) {
        let ctx = ctx.as_context();
        match self {
            Self::Instance(value) => {
                let instance = ctx.store.inner.resolve_instance(&value);
                if let Some(owner) = instance.perry_owner_context() {
                    visit(Edge::HostContext(owner));
                }
                instance.visit_perry_resources(|value| visit(Edge::Resource(value)));
            }
            Self::Func(value) => match ctx.store.inner.resolve_func(&value) {
                FuncEntity::Wasm(function) => {
                    visit(Edge::Resource(Self::Instance(*function.instance())))
                }
                FuncEntity::Host(function) => {
                    if let Some(context) = function.perry_host_context {
                        visit(Edge::HostContext(context));
                    }
                }
            },
            Self::Table(value) => {
                for index in 0..value.size(&ctx) {
                    visit_value(
                        value.get(&ctx, index).expect("bounded table index"),
                        &mut visit,
                    );
                }
            }
            Self::Global(value) => visit_value(value.get(&ctx), &mut visit),
            Self::ElementSegment(value) => {
                let segment = ctx.store.inner.resolve_element(&value);
                for value in segment.items() {
                    visit_value((*value).with_type(segment.ty()), &mut visit);
                }
            }
            Self::Memory(_) | Self::ExternRef(_) | Self::DataSegment(_) => {}
        }
    }
}
