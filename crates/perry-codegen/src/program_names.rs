//! What names of other modules stand for, answered name by name.
//!
//! A module's object rests on the answers its lowering asked for
//! ([`crate::read_log`]), the absent ones too: an alias that is added later
//! under a name the module asked about is a changed answer. So nothing here
//! hands out the rows: a reader asks for a name, and that is noted.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use perry_hir::types::Type;
use perry_hir::EnumValue;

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

/// The value of an enum member; a number is the same only bit for bit.
#[derive(Clone, Debug)]
struct EnumMember(EnumValue);

impl EnumMember {
    fn content(&self) -> (u8, u64, &str) {
        match &self.0 {
            EnumValue::Number(n) => (0, n.to_bits(), ""),
            EnumValue::String(s) => (1, 0, s),
            EnumValue::Computed => (2, 0, ""),
        }
    }
}

impl PartialEq for EnumMember {
    fn eq(&self, other: &Self) -> bool {
        self.content() == other.content()
    }
}

impl Hash for EnumMember {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.content().hash(state);
    }
}

/// The members of the enums a module imports, by the name the enum has in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImportedEnums(Table<(String, String), EnumMember, 10>);

impl ImportedEnums {
    /// Add the enum `name`. A member that is already there stays.
    pub fn add(&mut self, name: &str, members: &[(String, EnumValue)]) {
        for (member, value) in members {
            self.0
                .rows_mut()
                .entry((name.to_string(), member.clone()))
                .or_insert_with(|| EnumMember(value.clone()));
        }
    }

    fn get(&self, member: &(String, String)) -> Option<&EnumValue> {
        self.0.get(member).map(|member| &member.0)
    }

    pub(crate) fn answer_noted(&self, query: &Query, places: &Places) -> Option<u64> {
        self.0.answer_noted(query, places)
    }
}

/// Every enum member a module can name, by enum and member.
#[derive(Default)]
pub struct EnumTable {
    own: HashMap<(String, String), EnumValue>,
    imported: ImportedEnums,
}

impl EnumTable {
    #[cfg(test)]
    pub(crate) fn of<const N: usize>(own: [((String, String), EnumValue); N]) -> Self {
        Self {
            own: own.into(),
            imported: ImportedEnums::default(),
        }
    }

    pub(crate) fn new(enums: &[perry_hir::Enum], imported: ImportedEnums) -> Self {
        let own = enums.iter().flat_map(|e| {
            let members = e.members.iter();
            members.map(|m| ((e.name.clone(), m.name.clone()), m.value.clone()))
        });
        Self {
            own: own.collect(),
            imported,
        }
    }

    /// The module's own enums win, and are part of its HIR: only a member
    /// they do not have is a question to the program.
    pub(crate) fn get(&self, member: &(String, String)) -> Option<&EnumValue> {
        self.own.get(member).or_else(|| self.imported.get(member))
    }
}
