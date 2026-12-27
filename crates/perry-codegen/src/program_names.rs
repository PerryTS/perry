//! What names of other modules stand for, answered name by name.
//!
//! A module's object rests on the answers its lowering asked for
//! ([`crate::read_log`]), the absent ones too: an alias that is added later
//! under a name the module asked about is a changed answer. So nothing here
//! hands out the rows: a reader asks for a name, and that is noted.

use std::hash::{Hash, Hasher};

use perry_hir::types::Type;

use crate::read_log::{Places, Query, Table};

/// A type, hashed by what it says.
#[derive(Clone, Debug, PartialEq)]
struct AliasType(Type);

impl Hash for AliasType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        perry_hir::stable_hash::hash_type(&self.0).hash(state);
    }
}

/// The type aliases of the program, by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TypeAliases(Table<String, AliasType, 9>);

impl TypeAliases {
    /// The type `name` is an alias of. An alias of an alias is asked for
    /// step by step.
    pub fn get(&self, name: &str) -> Option<&Type> {
        self.0.get(name).map(|alias| &alias.0)
    }

    pub(crate) fn answer_noted(&self, query: &Query, places: &Places) -> Option<u64> {
        self.0.answer_noted(query, places)
    }
}

impl FromIterator<(String, Type)> for TypeAliases {
    fn from_iter<I: IntoIterator<Item = (String, Type)>>(aliases: I) -> Self {
        let aliases = aliases.into_iter();
        Self(aliases.map(|(name, ty)| (name, AliasType(ty))).collect())
    }
}

impl<const N: usize> From<[(String, Type); N]> for TypeAliases {
    fn from(aliases: [(String, Type); N]) -> Self {
        aliases.into_iter().collect()
    }
}
