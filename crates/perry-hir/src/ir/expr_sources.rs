use super::*;

use std::borrow::Cow;
impl Expr {
    /// The spelling of the symbol this expression names when the compiler knows
    /// it: `@@__perry_wk_<name>` for a well-known symbol, the registry key for
    /// `Symbol.for("key")`. A registry key in the well-known form has no
    /// spelling, so a spelling names one symbol.
    pub fn known_symbol(&self) -> Option<Cow<'_, str>> {
        const WELL_KNOWN: &str = "@@__perry_wk_";
        match self {
            Expr::WellKnownSymbol(name) => Some(Cow::Owned(format!("{WELL_KNOWN}{name}"))),
            Expr::SymbolFor(key) => match key.as_ref() {
                Expr::String(key) if !key.starts_with(WELL_KNOWN) => Some(Cow::Borrowed(key)),
                _ => None,
            },
            _ => None,
        }
    }

    /// Source byte offset of the expression, for the variants that carry one
    /// (the construct's own position; 0 = built by the compiler with none).
    pub fn byte_offset(&self) -> Option<u32> {
        match self {
            Expr::Binary { byte_offset, .. }
            | Expr::Compare { byte_offset, .. }
            | Expr::Call { byte_offset, .. }
            | Expr::CallSpread { byte_offset, .. }
            | Expr::NativeMethodCall { byte_offset, .. }
            | Expr::PropertyGet { byte_offset, .. }
            | Expr::PropertySet { byte_offset, .. }
            | Expr::PropertyUpdate { byte_offset, .. }
            | Expr::IndexGet { byte_offset, .. }
            | Expr::IndexSet { byte_offset, .. }
            | Expr::IndexUpdate { byte_offset, .. }
            | Expr::Yield { byte_offset, .. }
            | Expr::New { byte_offset, .. }
            | Expr::NewDynamic { byte_offset, .. }
            | Expr::NewDynamicSpread { byte_offset, .. }
            | Expr::Closure { byte_offset, .. }
            | Expr::Conditional { byte_offset, .. }
            | Expr::StaticFieldSet { byte_offset, .. }
            | Expr::Logical { byte_offset, .. }
            | Expr::PutValueSet { byte_offset, .. }
            | Expr::DynamicImport { byte_offset, .. }
            | Expr::StaticMethodCall { byte_offset, .. }
            | Expr::ObjectSuperMethodCall { byte_offset, .. } => Some(*byte_offset),
            Expr::Await(_, o) | Expr::SuperCall(_, o) => Some(*o),
            _ => None,
        }
    }
}

impl Expr {
    /// A compound `o.k op= v` (13.15.3): the `PropertySet` whose value is a
    /// `Binary` with a read of the same key at the same offset on its left.
    /// That read is the compound's GetValue (step 2), its `UpdateGet` site;
    /// the store is its PutValue. `None` for every other expression. A site
    /// is (module, start, kind): the GetValue shares its start with the
    /// store, and with any ordinary read standing at the same member start,
    /// so a lookup tells them apart by this kind, never by the offset alone.
    pub fn compound_get(&self) -> Option<&Expr> {
        let Expr::PropertySet {
            object,
            property,
            value,
            byte_offset,
            ..
        } = self
        else {
            return None;
        };
        if *byte_offset == 0 || matches!(object.as_ref(), Expr::PrivateGuard { .. }) {
            return None;
        }
        let Expr::Binary { left, .. } = value.as_ref() else {
            return None;
        };
        match left.as_ref() {
            Expr::PropertyGet {
                property: p,
                byte_offset: at,
                ..
            } if p == property && at == byte_offset => Some(left.as_ref()),
            _ => None,
        }
    }
}
