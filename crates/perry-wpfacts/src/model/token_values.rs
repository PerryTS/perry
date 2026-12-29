//! Each abstract value keeps its resolved runtime shape with its kind.

use super::{NO_NODE, NodeId, Tok, TokKind};
use crate::builtins::members::{self, Family};

pub struct TokenValue {
    pub kind: TokKind,
    pub shape: Option<usize>,
    /// A builtin namespace's intrinsic family (`members::ns_chain`), fixed
    /// by its kind and the solve's host table.
    pub family: Option<Family>,
    /// R-CONST-SRC: the value's one program-wide source node, the node a
    /// builtin model's operand naming it is (`Model::tok_src`); `NO_NODE`
    /// until first use.
    pub src: NodeId,
    /// The program may hold the value: a rule named it as one
    /// (`Model::tok`), or it arrived in a node's set
    /// (`Model::add_tokens_vd`). False: a question alone names it
    /// (`Model::tok_asked`).
    held: bool,
}

#[derive(Default)]
pub struct TokenValues(Vec<TokenValue>);

impl TokenValues {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn get(&self, i: usize) -> Option<&TokKind> {
        self.0.get(i).map(|v| &v.kind)
    }

    pub fn iter(&self) -> impl Iterator<Item = &TokKind> {
        self.0.iter().map(|v| &v.kind)
    }

    pub fn push(&mut self, kind: TokKind, shape: Option<usize>) {
        let family = match kind {
            TokKind::Builtin(ns) => Some(members::ns_chain(ns)),
            _ => None,
        };
        self.0.push(TokenValue {
            kind,
            shape,
            family,
            src: NO_NODE,
            held: false,
        });
    }

    pub fn held(&self, t: Tok) -> bool {
        self.0[t as usize].held
    }

    pub(crate) fn set_held(&mut self, t: Tok) {
        self.0[t as usize].held = true;
    }

    pub fn shape(&self, t: Tok) -> Option<usize> {
        self.0[t as usize].shape
    }

    /// The family at the tail of builtin namespace `t`'s chain
    /// (`members::ns_chain`; `None`: no namespace).
    pub(crate) fn family(&self, t: Tok) -> Option<Family> {
        self.0[t as usize].family
    }

    pub fn src(&self, t: Tok) -> NodeId {
        self.0[t as usize].src
    }

    pub fn set_src(&mut self, t: Tok, n: NodeId) {
        self.0[t as usize].src = n;
    }
}

impl std::ops::Index<usize> for TokenValues {
    type Output = TokKind;

    fn index(&self, i: usize) -> &TokKind {
        &self.0[i].kind
    }
}

/// One interning index, partitioned by the value kind. A key occurs in
/// exactly one bucket; runtime-function overlap never walks program values.
#[derive(Default)]
pub struct TokenIndex {
    ordinary: crate::pts::FxHashMap<TokKind, Tok>,
    builtin: crate::pts::FxHashMap<TokKind, Tok>,
}

impl TokenIndex {
    pub fn get(&self, kind: &TokKind) -> Option<&Tok> {
        match kind {
            TokKind::Builtin(_) | TokKind::BuiltinFn(_) => self.builtin.get(kind),
            _ => self.ordinary.get(kind),
        }
    }

    pub fn insert(&mut self, kind: TokKind, value: Tok) -> Option<Tok> {
        match kind {
            TokKind::Builtin(_) | TokKind::BuiltinFn(_) => self.builtin.insert(kind, value),
            _ => self.ordinary.insert(kind, value),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&TokKind, &Tok)> {
        self.ordinary.iter().chain(self.builtin.iter())
    }

    pub fn builtin_values(&self) -> impl Iterator<Item = &Tok> {
        self.builtin.values()
    }
}

impl std::ops::Index<&TokKind> for TokenIndex {
    type Output = Tok;

    fn index(&self, kind: &TokKind) -> &Tok {
        self.get(kind).expect("interned token")
    }
}
