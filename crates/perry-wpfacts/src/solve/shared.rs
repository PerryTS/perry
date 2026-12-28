//! Track writes and escapes of runtime objects shared by the program.

use super::*;

impl Model {
    /// A write through ⊤ under key `k` (`None`: computed, or a write of any
    /// key: a hard operation, an accessor, unmodeled code): on each escaped
    /// instance the key may hold any value.
    pub(crate) fn top_store(&mut self, k: Option<Atom>) {
        self.top_stored.insert(k);
    }

    /// The shared object (decision 151) token `t` is, if any.
    pub(crate) fn shared_of(&self, t: Tok) -> Option<Shared> {
        if t == TOP {
            return Some(Shared::Top);
        }
        if self.unresolved_namespace == Some(t) {
            return Some(Shared::UnresolvedNamespace);
        }
        match &self.toks[t as usize] {
            TokKind::ObjectProto => Some(Shared::ObjectProto),
            TokKind::Builtin(ns) => Some(Shared::Builtin(*ns)),
            TokKind::BuiltinFn(_) => Some(Shared::BuiltinFn),
            TokKind::NativeProto(n, ..) => Some(Shared::NativeProto(n.clone())),
            _ => None,
        }
    }

    /// The token of shared object `s` (`shared_of` inverted).
    #[cfg(test)]
    pub(crate) fn shared_tok(&mut self, s: &Shared) -> Tok {
        match s {
            Shared::Top => TOP,
            Shared::UnresolvedNamespace => builtins::unresolved_namespace(self),
            Shared::ObjectProto => self.tok(TokKind::ObjectProto),
            Shared::Builtin(ns) => self.tok(TokKind::Builtin(*ns)),
            Shared::BuiltinFn => self.tok(TokKind::BuiltinFn(crate::model::Native::Any)),
            Shared::NativeProto(n) => self.tok(TokKind::native_proto(n)),
        }
    }

    /// The global object tracks stores through TOP separately via global_in_top.
    pub(crate) fn named_shared(&self, t: Tok) -> Option<Shared> {
        self.shared_of(t)
            .filter(|s| !matches!(s, Shared::Top) && !builtins::global_object(self, t))
    }

    pub(crate) fn top_accessor(&mut self, key: Atom) {
        let named = self.atoms[key as usize] != crate::STAR_KEY;
        self.top_store(named.then_some(key));
    }
}
