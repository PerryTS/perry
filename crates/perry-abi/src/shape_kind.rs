//! The shape kind is shared by runtime births and compiled realm rows. This
//! is its one definition; each crate that names the type instantiates it
//! (`define_shape_object_kind!`), so the runtime's store and transition paths
//! compile the type as their own. Imported from this crate instead, the same
//! definition compiled `transition_cache_insert`, `restamp_object_store_kind`
//! and `twin_of` differently (a control build with a crate-local copy gave
//! main's code back exactly). The shared fact is `code()`, from this text.
///
/// An embedder that needs further kinds appends them after the shared ones
/// with fixed codes (`define_shape_object_kind!(pub(crate), extra { #[cfg(..)]
/// Name = 16 })`). Extra kinds are neither ordinary layouts nor exotic: they
/// keep their own internal methods and are never admitted by shape alone.
#[macro_export]
macro_rules! define_shape_object_kind {
    ($vis:vis) => {
        $crate::define_shape_object_kind!($vis, extra {});
    };
    ($vis:vis, extra { $($(#[$extra_meta:meta])* $extra:ident = $extra_code:literal),* $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
        $vis enum ShapeObjectKind {
            /// An ordinary object whose own slots are proven plain data (a class
            /// instance, or a class-less receiver a birth site marked
            /// `OBJ_FLAG_PLAIN_ORDINARY`) and that carries no Array-subclass numeric
            /// proof. The ONE kind a store may be admitted on by its ShapeId alone
            /// (charter step 3, `shapes_store_kind`).
            Ordinary,
            Class,
            /// A function object (`GC_TYPE_CLOSURE`) whose own properties are exactly
            /// the intrinsic ones (`name`, `length`, `prototype`) and whose
            /// [[Prototype]] is the intrinsic its body kind names (the shape's
            /// `proto_id`). Minted in the exotic band: no per-site own-slot cache may
            /// hold it, because a closure's +16 is not an inline slot.
            Function,
            /// A function object that carries anything else (a user property, a
            /// deleted or redefined intrinsic, an accessor, a recorded
            /// [[Prototype]]): the answer lives on the object.
            FunctionDictionary,
            /// The ordinary layout of [`ShapeObjectKind::Ordinary`], on a receiver
            /// whose own slots are NOT proven plain data: a class-less receiver no
            /// birth site marked ordinary (`URL`, `Object.prototype`, a typed-array
            /// prototype, or a runtime-born record). Reads
            /// treat it as `Ordinary`; a store is never admitted on it by shape.
            OrdinaryUnmarked,
            /// [`ShapeObjectKind::Ordinary`] carrying the Array-subclass packed-numeric
            /// proof (`array::subclass`). Entered only by publishing the proof and
            /// left by retiring it (or by any other shape change), so the proof is a
            /// shape transition and a store word naming an `Ordinary` id can never
            /// match a proof-carrying receiver.
            OrdinaryNumericProof,
            /// A native-module namespace whose own keys and reads come from its
            /// export surface. The namespace brand is part of shape identity, so an
            /// ordinary record with a module name in a data slot cannot impersonate it.
            NativeNamespace,
            /// A bound call/apply adapter with the ordinary five bound slots plus a
            /// resolved function operand in slot 5. Appended to preserve every earlier
            /// ordinal and the packed kind field of existing shape records.
            FunctionBoundCall,
            FunctionBoundApply,
            /// Ordinary bound function: target, receiver and partial-argument slots.
            FunctionBound,
            /// Ordinary slots and links, plus receiver-local native fallback when
            /// an ordinary read produces undefined. Absence proofs must retain
            /// collecting native forwarding.
            OrdinaryNativeAlias,
            /// Ordinary ObjectHeader slots with a birth-declared [[Call]] method.
            /// Unlike Function kinds, this is not a ClosureHeader allocation.
            CallableOrdinary,
            /// Runtime-born ordinary storage with native read forwarding, without
            /// the plain-store admission carried by OrdinaryNativeAlias.
            OrdinaryUnmarkedNativeAlias,
            /// A sloppy arguments object: named record [length, callee,
            /// @@iterator] with the elements inline after it (count from the
            /// GcHeader size word); added keys never take an element slot.
            Arguments,
            /// A strict (or non-simple-parameter) arguments object: as
            /// `Arguments`, `callee` is the %ThrowTypeError% accessor pair.
            ArgumentsStrict,
            /// The ordinary layout of a plain object whose array-index keys
            /// live in an elements store (`ObjectMeta::elements` under
            /// `OBJECT_META_FLAG_PLAIN_ELEMENTS`), not in its layout: its
            /// layout names no index key, so no reader may take a layout
            /// miss of an index key as absence, and no store is admitted on
            /// its ShapeId. Entered and left only by installing and removing
            /// the store (`array::subclass_elements`).
            OrdinaryIndexed,
            $($(#[$extra_meta])* $extra,)*
        }

        impl ShapeObjectKind {
            #[inline]
            pub fn is_native_alias(self) -> bool {
                matches!(
                    self,
                    Self::OrdinaryNativeAlias | Self::OrdinaryUnmarkedNativeAlias
                )
            }

            #[inline]
            pub fn is_function_layout(self) -> bool {
                matches!(
                    self,
                    Self::Function
                        | Self::FunctionBoundCall
                        | Self::FunctionBoundApply
                        | Self::FunctionBound
                )
            }

            /// A non-`GC_TYPE_OBJECT` receiver kind: minted in the exotic band.
            #[inline]
            pub fn is_exotic(self) -> bool {
                matches!(
                    self,
                    ShapeObjectKind::Function
                        | ShapeObjectKind::FunctionDictionary
                        | ShapeObjectKind::FunctionBoundCall
                        | ShapeObjectKind::FunctionBoundApply
                        | ShapeObjectKind::FunctionBound
                )
            }

            /// The kinds a mint re-derives from its receiver
            /// (`shapes_store_kind::mint_kind`): the ordinary layouts and
            /// [`ShapeObjectKind::OrdinaryIndexed`].
            #[inline]
            pub fn is_ordinary_family(self) -> bool {
                self.is_ordinary_layout() || matches!(self, Self::OrdinaryIndexed)
            }

            /// The ordinary object LAYOUT: every kind whose receiver reads exactly as
            /// an `Ordinary` one. What every layout / read consumer asks; only the
            /// store admission asks `== Ordinary`.
            #[inline]
            pub fn is_ordinary_layout(self) -> bool {
                matches!(
                    self,
                    ShapeObjectKind::Ordinary
                        | ShapeObjectKind::OrdinaryUnmarked
                        | ShapeObjectKind::OrdinaryNumericProof
                        | ShapeObjectKind::NativeNamespace
                        | ShapeObjectKind::OrdinaryNativeAlias
                        | ShapeObjectKind::CallableOrdinary
                        | ShapeObjectKind::OrdinaryUnmarkedNativeAlias
                )
            }

            /// The shared kind whose [`Self::code`] is `code` (an embedder kind
            /// is `None`): a compiler-owned row names its kind by code.
            #[inline]
            pub const fn from_shared_code(code: u64) -> Option<Self> {
                Some(match code {
                    0 => ShapeObjectKind::Ordinary,
                    1 => ShapeObjectKind::Class,
                    2 => ShapeObjectKind::Function,
                    3 => ShapeObjectKind::FunctionDictionary,
                    4 => ShapeObjectKind::OrdinaryUnmarked,
                    5 => ShapeObjectKind::OrdinaryNumericProof,
                    6 => ShapeObjectKind::NativeNamespace,
                    7 => ShapeObjectKind::FunctionBoundCall,
                    8 => ShapeObjectKind::FunctionBoundApply,
                    9 => ShapeObjectKind::FunctionBound,
                    10 => ShapeObjectKind::OrdinaryNativeAlias,
                    11 => ShapeObjectKind::CallableOrdinary,
                    12 => ShapeObjectKind::OrdinaryUnmarkedNativeAlias,
                    13 => ShapeObjectKind::Arguments,
                    14 => ShapeObjectKind::ArgumentsStrict,
                    15 => ShapeObjectKind::OrdinaryIndexed,
                    _ => return None,
                })
            }

            /// The discriminant `facts_key` folds and `ShapeRecord` stores. Stable:
            /// it is written into a record field, so the values may not be reordered.
            #[inline]
            pub const fn code(self) -> u64 {
                match self {
                    ShapeObjectKind::Ordinary => 0,
                    ShapeObjectKind::Class => 1,
                    ShapeObjectKind::Function => 2,
                    ShapeObjectKind::FunctionDictionary => 3,
                    ShapeObjectKind::OrdinaryUnmarked => 4,
                    ShapeObjectKind::OrdinaryNumericProof => 5,
                    ShapeObjectKind::NativeNamespace => 6,
                    ShapeObjectKind::FunctionBoundCall => 7,
                    ShapeObjectKind::FunctionBoundApply => 8,
                    ShapeObjectKind::FunctionBound => 9,
                    ShapeObjectKind::OrdinaryNativeAlias => 10,
                    ShapeObjectKind::CallableOrdinary => 11,
                    ShapeObjectKind::OrdinaryUnmarkedNativeAlias => 12,
                    ShapeObjectKind::Arguments => 13,
                    ShapeObjectKind::ArgumentsStrict => 14,
                    ShapeObjectKind::OrdinaryIndexed => 15,
                    // The kind's attributes repeat here so a `#[cfg]` drops the
                    // arm with the variant; its doc comment comes along too.
                    $($(#[$extra_meta])* #[allow(unused_doc_comments)] ShapeObjectKind::$extra => {
                        const _: () = assert!($extra_code > 15, "extra shape kinds follow the shared codes");
                        $extra_code
                    })*
                }
            }
        }
    };
}

define_shape_object_kind!(pub);

#[cfg(test)]
mod tests {
    mod extended {
        crate::define_shape_object_kind!(pub(crate), extra {
            /// An embedder-owned kind after the shared ones.
            Hosted = 16,
        });
    }

    #[test]
    fn extra_kinds_follow_the_shared_codes_and_stay_outside_shared_classes() {
        use extended::ShapeObjectKind as K;
        assert_eq!(K::OrdinaryIndexed.code(), 15);
        assert_eq!(K::Hosted.code(), 16);
        for code in 0..16 {
            assert_eq!(K::from_shared_code(code).map(K::code), Some(code));
        }
        assert!(K::from_shared_code(16).is_none());
        assert!(!K::Hosted.is_ordinary_layout());
        assert!(!K::Hosted.is_exotic());
        assert!(!K::Hosted.is_function_layout());
        assert!(!K::Hosted.is_native_alias());
        assert!(!K::Hosted.is_ordinary_family());
    }

    #[test]
    fn extra_kinds_leave_every_shared_kind_as_it_is() {
        use super::ShapeObjectKind as Shared;
        use extended::ShapeObjectKind as K;
        // Exhaustive: a new shared kind does not compile here until it joins `kinds`.
        let extended_of = |kind: Shared| match kind {
            Shared::Ordinary => K::Ordinary,
            Shared::Class => K::Class,
            Shared::Function => K::Function,
            Shared::FunctionDictionary => K::FunctionDictionary,
            Shared::OrdinaryUnmarked => K::OrdinaryUnmarked,
            Shared::OrdinaryNumericProof => K::OrdinaryNumericProof,
            Shared::NativeNamespace => K::NativeNamespace,
            Shared::FunctionBoundCall => K::FunctionBoundCall,
            Shared::FunctionBoundApply => K::FunctionBoundApply,
            Shared::FunctionBound => K::FunctionBound,
            Shared::OrdinaryNativeAlias => K::OrdinaryNativeAlias,
            Shared::CallableOrdinary => K::CallableOrdinary,
            Shared::OrdinaryUnmarkedNativeAlias => K::OrdinaryUnmarkedNativeAlias,
            Shared::Arguments => K::Arguments,
            Shared::ArgumentsStrict => K::ArgumentsStrict,
            Shared::OrdinaryIndexed => K::OrdinaryIndexed,
        };
        let kinds = [
            Shared::Ordinary,
            Shared::Class,
            Shared::Function,
            Shared::FunctionDictionary,
            Shared::OrdinaryUnmarked,
            Shared::OrdinaryNumericProof,
            Shared::NativeNamespace,
            Shared::FunctionBoundCall,
            Shared::FunctionBoundApply,
            Shared::FunctionBound,
            Shared::OrdinaryNativeAlias,
            Shared::CallableOrdinary,
            Shared::OrdinaryUnmarkedNativeAlias,
            Shared::Arguments,
            Shared::ArgumentsStrict,
            Shared::OrdinaryIndexed,
        ];
        for (code, shared) in (0..).zip(kinds) {
            let extended = extended_of(shared);
            assert_eq!(shared.code(), code);
            assert_eq!(extended.code(), code);
            assert_eq!(shared.is_ordinary_family(), extended.is_ordinary_family());
        }
    }
}
