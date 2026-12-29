//! DEC 250: the intrinsic prototype lock, as one decision.
//!
//! The runtime asks it before a mutation of a sealed intrinsic prototype
//! reaches the object (the key's class read from the live layout's image
//! prefix); the whole-program facts ask it whether a read on an intrinsic
//! chain is final, so that no write the program can make changes what it
//! finds. Both sides classify the key and name the holder; the decision of
//! what the lock refuses lives here only.

use crate::BuiltinProto;

/// A locked intrinsic prototype: a [`BuiltinProto`] family's prototype, one
/// of the built-in iterator prototypes or one of the two generator prototypes
/// the runtime seals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockHolder {
    Proto(BuiltinProto),
    /// `%IteratorPrototype%`.
    Iterator,
    /// `%ArrayIteratorPrototype%`.
    ArrayIterator,
    /// `%GeneratorPrototype%`.
    Generator,
    /// `%AsyncGeneratorPrototype%`.
    AsyncGenerator,
    /// `%MapIteratorPrototype%`.
    MapIterator,
    /// `%SetIteratorPrototype%`.
    SetIterator,
    /// `%StringIteratorPrototype%`.
    StringIterator,
    /// `%RegExpStringIteratorPrototype%`.
    RegExpStringIterator,
    /// A prototype the runtime builds for a built-in constructor that is not
    /// a [`BuiltinProto`] family and whose realm row declares `lock`
    /// (`FormData`, `Temporal.*`, `Intl.ListFormat`, ...): its image members
    /// are locked, adds stay open, like the generator prototypes. What else is
    /// refused follows from how its instances read it.
    Runtime(InstanceReads),
    /// The realm global (and `console`), when INTERPRETED code writes it
    /// (R-INTERP-NS, owner 2026-12-13): its image members are final for that
    /// code, which may still add members. Compiled code writes it freely
    /// (owner ruling 2026-11-03).
    Namespace,
    /// Any other built-in object (a prototype, a namespace such as `Math`, a
    /// constructor's statics), when INTERPRETED code writes it (owner
    /// 2026-12-28): that code adds no member, does not change `constructor`
    /// and does not relink the object, beside what the object's own lock
    /// refuses every writer. Whole-program facts read a key of a built-in that
    /// neither the realm nor the program's compiled code gives it as absent,
    /// and its `constructor` and prototype as the realm's, so a change by
    /// interpreted code would not be seen.
    Interpreted,
}

/// How far a member read on a genuine instance of a [`LockHolder::Runtime`]
/// family goes into the program's changes of the prototype. The lock refuses
/// what no such read honors, and nothing else (an instance of a program
/// subclass is not a genuine instance).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceReads {
    /// Built-in members by name; every other key through the prototype and
    /// its chain: a relink and an own `__proto__` are honored.
    Chain,
    /// Built-in members by name; every other key among the prototype's own
    /// keys, never past it: a relink is ignored, so refused.
    Own,
    /// By name only: a relink and an own `__proto__` are ignored, so refused.
    Name,
}

/// What the realm row of a runtime-built prototype declares about its lock
/// (`FormData.prototype, lock = name`): the runtime's build script makes the
/// constant from the row, the installer that builds the prototype hands it to
/// the lock. A row without the attribute declares no lock: the prototype takes
/// the program's member, as in node.
///
/// A prototype is declared locked where every read on a genuine instance
/// answers its built-in members by name, so that a replaced member was stored
/// and ignored. One with a member that some instance or some spelling of the
/// call reads is not (`%TypedArray%`, shared by every element kind; `Headers`,
/// `URLSearchParams`, `TextDecoder`, `ReadableStream`, `WeakRef`, ... through
/// an `any` receiver).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrototypeLock {
    pub reads: InstanceReads,
    /// Its string-keyed members whose rows declare `member = replaceable`.
    pub replaceable: &'static [&'static str],
}

impl LockHolder {
    /// The prototypes on which the program adds no key (DEC 250 (i)):
    /// compiled code relies on keys being absent there (own-key misses, "a
    /// plain object is not iterable", `IteratorClose` finding no `return`).
    #[inline(always)]
    pub const fn add_locked(self) -> bool {
        matches!(
            self,
            LockHolder::Proto(BuiltinProto::Object | BuiltinProto::Function)
                | LockHolder::Iterator
                | LockHolder::ArrayIterator
                | LockHolder::Interpreted
        )
    }

    /// The prototypes that never gain a `return` ([`LockKey::Close`]): the
    /// add-locked ones, and the iterator prototypes of a `Map`, a `Set` and a
    /// string. A `for...of` over a value typed as one of those walks it by
    /// index and makes no iterator, so an early exit has no `IteratorClose` to
    /// find the method with; any other member may be added there.
    #[inline(always)]
    pub const fn close_locked(self) -> bool {
        self.add_locked()
            || matches!(
                self,
                LockHolder::MapIterator | LockHolder::SetIterator | LockHolder::StringIterator
            )
    }

    /// The prototypes that never gain an array index (DEC 250 (i)): the
    /// add-locked ones and `%Array.prototype%`, which has no element room
    /// (array hole and out-of-bounds reads rely on it).
    #[inline(always)]
    pub const fn index_locked(self) -> bool {
        self.add_locked() || matches!(self, LockHolder::Proto(BuiltinProto::Array))
    }
}

/// The key a mutation names, as the lock classifies it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockKey {
    /// `constructor`: compiled code may patch it on every built-in prototype
    /// (owner ruling 2026-11-03; Next.js redefines
    /// `Date.prototype.constructor`), interpreted code may not
    /// ([`LockHolder::Interpreted`]). The key
    /// is exempt, not one mutation of it: after its (admitted) delete,
    /// defining it again is an add of the same exempt key.
    Constructor,
    /// An own key the realm image gave the prototype.
    Image,
    /// An own key the realm image gave the prototype whose realm row declares
    /// it `member = replaceable` (`Intl.DurationFormat.prototype.format`, owner
    /// 2026-12-22; `crypto.subtle`), or a symbol-keyed one of a
    /// [`LockHolder::Runtime`] prototype ([`read_by_protocol`]): the program
    /// replaces, redefines and deletes it freely.
    Replaceable,
    /// An array index the image does not give the prototype.
    Index,
    /// `"__proto__"` when the image does not give it to the prototype: no
    /// locked prototype gains it as an own key (G1, owner 2026-12-13), so a
    /// `__proto__` lookup that reaches a locked prototype goes on to what the
    /// image put on the chain, the `%Object.prototype%` accessor. Node admits
    /// the add; a compiled program meets a TypeError.
    Proto,
    /// `"return"` when the image does not give it to the prototype: what
    /// `IteratorClose` (ECMA-262 7.4.11) looks up ([`read_by_close`]).
    Close,
    /// Any other key (not own, or own because the program added it).
    Absent,
}

/// What a mutation does to the prototype it reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMutation {
    /// A value store into an existing own key.
    Replace,
    /// `delete`.
    Delete,
    /// `Object.defineProperty` of an own key (of a key that is not own: an
    /// [`LockMutation::Add`]).
    Redefine,
    /// A key-add, by a store or a definition.
    Add,
    /// `Object.setPrototypeOf` / `__proto__ =`.
    Relink,
}

/// Does the lock refuse `mutation` of `key` on `holder`?
#[inline(always)]
pub const fn refuses(holder: LockHolder, key: LockKey, mutation: LockMutation) -> bool {
    match (key, mutation) {
        (_, LockMutation::Relink) => !matches!(holder, LockHolder::Runtime(InstanceReads::Chain)),
        (LockKey::Constructor, _) => matches!(holder, LockHolder::Interpreted),
        (LockKey::Replaceable, _) => false,
        (LockKey::Image, _) => !matches!(holder, LockHolder::Interpreted),
        // Not own: nothing to replace, delete or redefine.
        (
            LockKey::Index | LockKey::Proto | LockKey::Close | LockKey::Absent,
            LockMutation::Replace | LockMutation::Delete | LockMutation::Redefine,
        ) => false,
        (LockKey::Index, LockMutation::Add) => holder.index_locked(),
        (LockKey::Proto, LockMutation::Add) => !matches!(
            holder,
            LockHolder::Runtime(InstanceReads::Chain | InstanceReads::Own)
        ),
        (LockKey::Close, LockMutation::Add) => holder.close_locked(),
        (LockKey::Absent, LockMutation::Add) => holder.add_locked(),
    }
}

/// Is what a lookup of `key` finds on `holder` final: does the lock refuse
/// every mutation that changes it (an own key's value, attributes and
/// presence; an absent key's absence)? What a final answer leaves to the
/// next prototype on the chain is for the caller to ask there.
#[inline(always)]
pub const fn final_on(holder: LockHolder, key: LockKey) -> bool {
    match key {
        LockKey::Replaceable => false,
        LockKey::Constructor | LockKey::Image => {
            refuses(holder, key, LockMutation::Replace)
                && refuses(holder, key, LockMutation::Delete)
                && refuses(holder, key, LockMutation::Redefine)
        }
        LockKey::Index | LockKey::Proto | LockKey::Close | LockKey::Absent => {
            refuses(holder, key, LockMutation::Add)
        }
    }
}

/// Is member `key` (a realm key: `subtle`, `@@iterator`) of a
/// [`LockHolder::Runtime`] prototype symbol-keyed? A protocol reads such a
/// member through the property, never by name: the program's replacement
/// answers, as in node, so its key is [`LockKey::Replaceable`].
pub fn read_by_protocol(key: &str) -> bool {
    key.starts_with("@@")
}

/// Is `key` the member `IteratorClose` reads (ECMA-262 7.4.11 step 3,
/// GetMethod(iterator, "return"))? Where the image does not give it to the
/// prototype, its key is [`LockKey::Close`].
pub fn read_by_close(key: &str) -> bool {
    key == "return"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_table() {
        let array = LockHolder::Proto(BuiltinProto::Array);
        let string = LockHolder::Proto(BuiltinProto::String);
        let object = LockHolder::Proto(BuiltinProto::Object);
        let function = LockHolder::Proto(BuiltinProto::Function);
        let all = [
            array,
            string,
            object,
            function,
            LockHolder::Iterator,
            LockHolder::ArrayIterator,
            LockHolder::Generator,
            LockHolder::AsyncGenerator,
            LockHolder::MapIterator,
            LockHolder::SetIterator,
            LockHolder::StringIterator,
            LockHolder::RegExpStringIterator,
            LockHolder::Runtime(InstanceReads::Chain),
            LockHolder::Runtime(InstanceReads::Own),
            LockHolder::Runtime(InstanceReads::Name),
        ];
        for h in all {
            for m in [
                LockMutation::Replace,
                LockMutation::Delete,
                LockMutation::Redefine,
            ] {
                assert!(refuses(h, LockKey::Image, m));
                assert!(!refuses(h, LockKey::Constructor, m));
                assert!(!refuses(h, LockKey::Replaceable, m));
                assert!(!refuses(h, LockKey::Absent, m));
                assert!(!refuses(h, LockKey::Close, m));
            }
            let closes = [
                object,
                function,
                LockHolder::Iterator,
                LockHolder::ArrayIterator,
                LockHolder::MapIterator,
                LockHolder::SetIterator,
                LockHolder::StringIterator,
            ]
            .contains(&h);
            assert_eq!(refuses(h, LockKey::Close, LockMutation::Add), closes);
            assert_eq!(final_on(h, LockKey::Close), closes);
            let reads = match h {
                LockHolder::Runtime(reads) => reads,
                _ => InstanceReads::Name,
            };
            assert_eq!(
                refuses(h, LockKey::Absent, LockMutation::Relink),
                reads != InstanceReads::Chain
            );
            let proto_add = reads == InstanceReads::Name;
            assert_eq!(refuses(h, LockKey::Proto, LockMutation::Add), proto_add);
            assert!(!refuses(h, LockKey::Proto, LockMutation::Redefine));
            assert_eq!(final_on(h, LockKey::Proto), proto_add);
            assert!(!refuses(h, LockKey::Constructor, LockMutation::Add));
            assert!(final_on(h, LockKey::Image));
            assert!(!final_on(h, LockKey::Constructor));
            assert!(!final_on(h, LockKey::Replaceable));
        }
        for h in [
            object,
            function,
            LockHolder::Iterator,
            LockHolder::ArrayIterator,
            LockHolder::Interpreted,
        ] {
            assert!(refuses(h, LockKey::Absent, LockMutation::Add));
            assert!(final_on(h, LockKey::Absent));
        }
        for h in [
            array,
            string,
            LockHolder::Generator,
            LockHolder::AsyncGenerator,
            LockHolder::MapIterator,
            LockHolder::SetIterator,
            LockHolder::StringIterator,
            LockHolder::RegExpStringIterator,
            LockHolder::Runtime(InstanceReads::Chain),
            LockHolder::Runtime(InstanceReads::Own),
            LockHolder::Runtime(InstanceReads::Name),
        ] {
            assert!(!refuses(h, LockKey::Absent, LockMutation::Add));
            assert!(!final_on(h, LockKey::Absent));
        }
        let interpreted = LockHolder::Interpreted;
        for key in [LockKey::Index, LockKey::Proto, LockKey::Close] {
            assert!(refuses(interpreted, key, LockMutation::Add));
        }
        for m in [
            LockMutation::Replace,
            LockMutation::Delete,
            LockMutation::Redefine,
        ] {
            assert!(!refuses(interpreted, LockKey::Image, m));
            assert!(refuses(interpreted, LockKey::Constructor, m));
            assert!(!refuses(LockHolder::Namespace, LockKey::Constructor, m));
        }
        assert!(refuses(
            interpreted,
            LockKey::Constructor,
            LockMutation::Add
        ));
        assert!(refuses(interpreted, LockKey::Image, LockMutation::Relink));
        assert!(final_on(interpreted, LockKey::Constructor));
        assert!(!refuses(
            LockHolder::Namespace,
            LockKey::Absent,
            LockMutation::Add
        ));
        assert!(final_on(array, LockKey::Index));
        assert!(final_on(object, LockKey::Index));
        assert!(!final_on(string, LockKey::Index));
        assert!(!final_on(LockHolder::Generator, LockKey::Index));
        assert!(!final_on(LockHolder::MapIterator, LockKey::Index));
    }
}
