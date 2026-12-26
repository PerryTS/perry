//! The parts of the patched set, each shared by every copy that has it.
//!
//! Every lowered module works with a copy of the set, and a `perry dev`
//! session keeps the copy of each module. The set grows with the program, so
//! a copy holds only what no copy before it has.

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

use perry_parser::reads::{digest_of, digest_of_text, Digest};

use super::PatchedBuiltins;

/// A value its copies share until one of them is written to.
#[derive(Default)]
pub struct Kept<T>(Arc<Valued<T>>);

#[derive(Default)]
struct Valued<T> {
    value: T,
    /// Of the value's text, once it was asked for.
    digest: OnceLock<Digest>,
}

impl<T: Clone> Clone for Valued<T> {
    /// A copy is made to be written to.
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            digest: OnceLock::new(),
        }
    }
}

impl<T> Clone for Kept<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Kept<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.value.fmt(f)
    }
}

impl<T: PartialEq> PartialEq for Kept<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.value == other.0.value
    }
}

impl<T: Eq> Eq for Kept<T> {}

impl<T> From<T> for Kept<T> {
    fn from(value: T) -> Self {
        Self(Arc::new(Valued {
            value,
            digest: OnceLock::new(),
        }))
    }
}

impl<T> Deref for Kept<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0.value
    }
}

impl<T: Clone> DerefMut for Kept<T> {
    fn deref_mut(&mut self) -> &mut T {
        let own = Arc::make_mut(&mut self.0);
        own.digest = OnceLock::new();
        &mut own.value
    }
}

impl<T: PartialEq + std::fmt::Debug> Kept<T> {
    /// Go on with `before` when nothing was added to it.
    fn settle(&mut self, before: &Self) {
        if self == before {
            *self = before.clone();
        }
    }

    fn digest(&self) -> Digest {
        *self.0.digest.get_or_init(|| digest_of_text(&self.0.value))
    }
}

impl PatchedBuiltins {
    /// Share with `before`, the set this one was a copy of, what is the same
    /// in both.
    pub(super) fn share_with(&mut self, before: &Self) {
        self.entries.settle(&before.entries);
        self.static_unresolved.settle(&before.static_unresolved);
        self.static_named.settle(&before.static_named);
    }

    /// The digest of the whole set. Each part is read once, however many
    /// copies share it.
    pub fn digest(&self) -> Digest {
        // The pattern names every field, so a new one cannot be left out.
        let Self {
            entries,
            dynamic_code_reach,
            namespace_pairs,
            static_unresolved,
            static_named,
            helpers,
        } = self;
        let helpers: Vec<Digest> = helpers.iter().map(Kept::digest).collect();
        digest_of(&(
            entries.digest(),
            dynamic_code_reach,
            namespace_pairs,
            static_unresolved.digest(),
            static_named.digest(),
            helpers,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(source: &str) -> swc_ecma_ast::Module {
        let mut cache = perry_diagnostics::SourceCache::new();
        perry_parser::parse_typescript_with_cache(source, "test.ts", &mut cache)
            .expect("parse")
            .module
    }

    #[test]
    fn a_second_walk_adds_nothing() {
        let sources = [
            "export function swap(target: any, key: string) { target[key] = () => 1; }",
            "import * as fs from 'node:fs'; import { swap } from './a'; swap(fs, 'existsSync');",
            "Math.max = () => 0; const o: any = {}; o.other = 1;",
        ];
        let modules = sources.map(parsed);
        let mut set = PatchedBuiltins::new();
        for module in &modules {
            super::super::scan_module(module, &mut set);
        }
        assert!(
            set.iter().any(|(_, member)| member == "existsSync"),
            "the helper of one module is followed from another: {set:?}"
        );
        let (first, digest) = (set.clone(), set.digest());
        for module in &modules {
            let before = set.clone();
            super::super::scan_module(module, &mut set);
            assert!(Arc::ptr_eq(&set.entries.0, &before.entries.0));
            assert!(Arc::ptr_eq(
                &set.static_unresolved.0,
                &before.static_unresolved.0
            ));
        }
        assert_eq!(set.helpers.len(), first.helpers.len());
        assert_eq!((set.digest(), &set), (digest, &first));
    }

    #[test]
    fn a_copy_shares_what_it_does_not_change() {
        let mut first: Kept<Vec<u32>> = vec![1, 2].into();
        let digest = first.digest();
        let mut copy = first.clone();
        copy.push(3);
        assert_eq!((first.len(), copy.len()), (2, 3));
        assert_ne!(copy.digest(), digest);
        copy.pop();
        assert_eq!(copy.digest(), digest);
        assert!(!Arc::ptr_eq(&copy.0, &first.0));
        copy.settle(&first);
        assert!(Arc::ptr_eq(&copy.0, &first.0));
        // A write to the only copy is seen by the digest too.
        drop(copy);
        first.push(4);
        assert_ne!(first.digest(), digest);
    }
}
