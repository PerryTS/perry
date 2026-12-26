use std::any::Any;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use perry_parser::reads::{self, digest_of_text, Digest, Question};

/// Declared instance field types per class name, of every class a first module
/// walk lowered. The second walk's modules all read the one map: a module's
/// own classes win over it ([`crate::lower::LoweringContext`] lookups).
pub type ImportedClassFields =
    std::sync::Arc<std::collections::HashMap<String, Vec<(String, crate::types::Type)>>>;

/// Own+inherited accessor names per class name, shared like
/// [`ImportedClassFields`].
pub type ImportedClassAccessors =
    std::sync::Arc<std::collections::HashMap<String, ClassAccessorNames>>;

/// The two maps of the walk under way, for a question about them that is asked
/// again ([`Asked`]).
static PROGRAM: Mutex<Option<(ImportedClassFields, ImportedClassAccessors)>> = Mutex::new(None);

/// A walk of a recorded program starts with these maps.
pub fn install_imported_classes(fields: &ImportedClassFields, accessors: &ImportedClassAccessors) {
    let mut program = PROGRAM.lock().unwrap_or_else(PoisonError::into_inner);
    *program = Some((Arc::clone(fields), Arc::clone(accessors)));
}

/// What the maps say of one class.
struct Asked(String);

impl Question for Asked {
    fn name(&self) -> String {
        format!("imported class {}", self.0)
    }

    fn again(&self, _: &dyn Any) -> Digest {
        let program = PROGRAM.lock().unwrap_or_else(PoisonError::into_inner);
        let found = program.as_ref();
        digest_of_text(&(
            found.and_then(|(fields, _)| fields.get(&self.0)),
            found.and_then(|(_, accessors)| accessors.get(&self.0)),
        ))
    }
}

/// The classes a module asked the maps for, each noted once in the open log.
#[derive(Default)]
pub(crate) struct AskedClasses(RefCell<HashSet<String>>);

impl AskedClasses {
    pub(crate) fn note(&self, class_name: &str) {
        if reads::capturing() && !self.0.borrow().contains(class_name) {
            self.0.borrow_mut().insert(class_name.to_owned());
            reads::note_state(|| {
                let asked = Asked(class_name.to_owned());
                let answer = asked.again(&());
                (Arc::new(asked), answer)
            });
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClassAccessorNames {
    pub getter_names: Vec<String>,
    pub setter_names: Vec<String>,
    /// #5592: the class (or an ancestor) declares at least one accessor with a
    /// COMPUTED key (`get [expr]()` / `set [expr](v)`). Its property name can't
    /// be known statically, so callers that decide whether
    /// `obj.prototype.<x> = v` should invoke a setter must treat this class as
    /// "possibly has an accessor named <x>" for any `<x>`.
    pub has_computed: bool,
}

impl ClassAccessorNames {
    pub fn is_empty(&self) -> bool {
        self.getter_names.is_empty() && self.setter_names.is_empty() && !self.has_computed
    }

    pub fn contains_any(&self, name: &str) -> bool {
        self.getter_names.iter().any(|n| n == name) || self.setter_names.iter().any(|n| n == name)
    }

    pub fn insert_getter(&mut self, name: String) -> bool {
        if self.getter_names.iter().any(|n| n == &name) {
            false
        } else {
            self.getter_names.push(name);
            true
        }
    }

    pub fn insert_setter(&mut self, name: String) -> bool {
        if self.setter_names.iter().any(|n| n == &name) {
            false
        } else {
            self.setter_names.push(name);
            true
        }
    }

    pub fn extend_from(&mut self, other: &Self) -> bool {
        let mut changed = false;
        for name in &other.getter_names {
            changed |= self.insert_getter(name.clone());
        }
        for name in &other.setter_names {
            changed |= self.insert_setter(name.clone());
        }
        if other.has_computed && !self.has_computed {
            self.has_computed = true;
            changed = true;
        }
        changed
    }
}
