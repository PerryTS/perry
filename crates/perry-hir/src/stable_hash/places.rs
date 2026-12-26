//! A module's source positions, each named by its place in the module.
//!
//! The stable hash leaves positions out, so an edit that only moves code keeps
//! a module's hash. What names a site by its position must then name it by its
//! place: the position's rank in the order in which the serialization first
//! meets it. [`identify_module`] puts the places into the hash, so two modules
//! of one identity have the same nodes and the same nodes share a position.
//! Position for position, one is then the other one moved.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::{hash_module_with, Djb2Hasher, StableHasher};
use crate::ir::Module;

/// The positions of one module, by place.
#[derive(Clone, Debug)]
pub struct Places {
    at: Vec<u32>,
    place: HashMap<u32, u32>,
    unmoved: OnceLock<u64>,
}

/// No module: only the position 0 of nodes without a source has a place.
impl Default for Places {
    fn default() -> Self {
        let mut places = Self {
            at: Vec::new(),
            place: HashMap::new(),
            unmoved: OnceLock::new(),
        };
        places.enter(0);
        places
    }
}

impl Places {
    fn enter(&mut self, at: u32) -> u32 {
        *self.place.entry(at).or_insert_with(|| {
            self.at.push(at);
            self.at.len() as u32 - 1
        })
    }

    /// The place of a position; `None`: no node of the module is there.
    pub fn of(&self, at: u32) -> Option<u32> {
        self.place.get(&at).copied()
    }

    /// The position at a place.
    pub fn at(&self, place: u32) -> Option<u32> {
        self.at.get(place as usize).copied()
    }

    /// Every position, in the order of the places.
    pub fn positions(&self) -> &[u32] {
        &self.at
    }

    /// The hash of every position: equal for two modules of one identity when
    /// no node of the module moved.
    pub fn unmoved(&self) -> u64 {
        *self.unmoved.get_or_init(|| {
            let mut hash = Djb2Hasher::new();
            for at in &self.at {
                hash.write(&at.to_le_bytes());
            }
            hash.finish()
        })
    }
}

struct Identity {
    hash: Djb2Hasher,
    places: Places,
}

impl StableHasher for Identity {
    fn write(&mut self, bytes: &[u8]) {
        self.hash.write(bytes);
    }
    fn finish(&self) -> u64 {
        self.hash.finish()
    }
    fn position(&mut self, at: u32) {
        let place = self.places.enter(at);
        self.hash.write(&place.to_le_bytes());
    }
}

/// The hash of a module and of which of its nodes share a source position,
/// and the places of its positions. Equal hashes: a place names the same nodes
/// in both modules.
pub fn identify_module(m: &Module) -> (u64, Places) {
    let mut identity = Identity {
        hash: Djb2Hasher::new(),
        places: Places::default(),
    };
    hash_module_with(m, &mut identity);
    (identity.hash.finish(), identity.places)
}
