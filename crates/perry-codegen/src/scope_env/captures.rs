//! The capture map of one closure body: binding id -> capture index.
//!
//! A captured scope group is one capture slot, and every member of the group
//! reads through it, named by the body or not (a body can inline a
//! constructor, whose ids it does not name). A group can hold thousands of
//! bindings and thousands of closures can capture it, so the map holds one
//! entry per capture slot and finds a member through the module's
//! [`ScopeMap`]: building it costs what the body captures, not what the scope
//! declares.

use std::collections::HashMap;

use super::ScopeMap;

/// Empty (`Default`) outside closure bodies.
#[derive(Clone, Default)]
pub struct CaptureMap<'a> {
    /// Capture key (`ScopeMap::capture_key`) -> capture index.
    slots: HashMap<u32, u32>,
    scope_map: Option<&'a ScopeMap>,
}

impl<'a> CaptureMap<'a> {
    /// `layout` is the closure's capture list in slot order, already collapsed
    /// onto capture keys (`ScopeMap::collapse_captures`).
    pub(crate) fn new(layout: &[u32], scope_map: &'a ScopeMap) -> Self {
        let slots = layout
            .iter()
            .enumerate()
            .map(|(index, key)| (*key, index as u32))
            .collect();
        Self {
            slots,
            scope_map: Some(scope_map),
        }
    }

    /// The capture index binding `id` is read through.
    pub fn get(&self, id: &u32) -> Option<&u32> {
        if self.slots.is_empty() {
            return None;
        }
        let key = self.scope_map.map_or(*id, |map| map.capture_key(*id));
        self.slots.get(&key)
    }

    pub fn contains_key(&self, id: &u32) -> bool {
        self.get(id).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Every captured binding, each member of a captured group included, in no
    /// particular order; a group's key can come twice. This is as long as the
    /// captured scopes: a caller that knows the ids it is after asks for those.
    pub(crate) fn binding_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.slots.keys().flat_map(move |key| {
            let members = self.scope_map.map_or(&[][..], |map| map.members(*key));
            std::iter::once(*key).chain(members.iter().copied())
        })
    }
}

impl std::ops::Index<&u32> for CaptureMap<'_> {
    type Output = u32;

    fn index(&self, id: &u32) -> &u32 {
        self.get(id).expect("the binding is captured")
    }
}
