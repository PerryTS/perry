//! Runtime declarations using the step-0 ABI, shared with emitted code.
use super::layout_desc::{PerryLayoutDesc, PerryLayoutKey, StaticAtom};
use crate::gc::GcHeader;
use crate::string::StringHeader;

// The symbol suffix is explicit because macro_rules cannot hex-encode a string
// into an export name. The bytes themselves occur once, with the image's NUL
// and the FNV hash both derived here. Existing runtime atoms are reused.
macro_rules! runtime_atom {
    (reuse $name:ident, $bytes:literal, $symbol:literal) => {
        #[allow(non_snake_case)]
        pub(crate) mod $name {
            pub(crate) const HASH: u64 = super::atom_hash($bytes.as_bytes());
            unsafe extern "C" {
                #[link_name = concat!("perry_image_literal_0_", $symbol)]
                pub(super) safe static IMAGE: crate::gc::GcHeader;
            }
        }
        // A const-readable view of the existing atom's facts. Its string
        // names the original record; no second atom/image symbol is defined.
        pub(crate) static $name: StaticAtom = StaticAtom {
            hash: $name::HASH,
            string: std::ptr::addr_of!($name::IMAGE)
                .cast::<u8>()
                .wrapping_add(crate::gc::GC_HEADER_SIZE)
                .cast(),
            kind: crate::codegen_abi::ATOM_KIND_STRING,
            _pad: [0; 3],
            index: 0,
        };
    };
    ($name:ident, $bytes:literal, $symbol:literal) => {
        #[allow(non_snake_case)]
        pub(crate) mod $name {
            use super::*;
            pub(crate) const HASH: u64 = atom_hash($bytes.as_bytes());
            #[cfg_attr(not(target_family = "wasm"), used(linker))]
            #[linkage = "weak_odr"]
            #[unsafe(export_name = concat!("perry_image_literal_0_", $symbol))]
            #[cfg_attr(
                target_vendor = "apple",
                unsafe(link_section = "__TEXT,__perry_strings")
            )]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".perrystr$m"))]
            #[cfg_attr(
                not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
                unsafe(link_section = "perry_strings")
            )]
            pub(super) static IMAGE: ImageString<{ $bytes.len() + 1 }> =
                image_bytes(concat!($bytes, "\0").as_bytes());
        }
        #[cfg_attr(not(target_family = "wasm"), used(linker))]
        #[linkage = "weak_odr"]
        #[unsafe(export_name = concat!("perry_atom_", $symbol))]
        #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
        #[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
        #[cfg_attr(
            not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
            unsafe(link_section = "perry_atoms")
        )]
        pub(crate) static $name: StaticAtom = StaticAtom {
            hash: $name::HASH,
            string: std::ptr::addr_of!($name::IMAGE.string),
            kind: crate::codegen_abi::ATOM_KIND_STRING,
            _pad: [0; 3],
            index: 0,
        };
    };
}

// The function family records' info keys (`length`, `name`).
runtime_atom!(reuse FAMILY_ATOM_LENGTH, "length", "6c656e677468");
runtime_atom!(reuse FAMILY_ATOM_NAME, "name", "6e616d65");

const fn image_bytes<const N: usize>(bytes: &[u8]) -> ImageString<N> {
    assert!(bytes.len() == N);
    let mut result = [0; N];
    let mut i = 0;
    while i < N {
        result[i] = bytes[i];
        i += 1;
    }
    image(result)
}

// Atom, hash, attribute byte, storage slot (`None`: the key's position).
pub(crate) type LayoutAtom = (*const StaticAtom, u64, u8, Option<u32>);

/// What a prototype declaration says of the string key `name`
/// (R-UNBORN-CALL). An unborn intrinsic prototype is unwritten (every route
/// to a reference births it first, and a birth fills exactly the declared
/// keys), so its declaration is its own-key answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DeclaredKey {
    /// Not declared: the lookup continues on the declared `[[Prototype]]`.
    Absent,
    /// A builtin method: a writable, configurable, non-enumerable data key
    /// other than `constructor`. Asked only of layouts whose every such key
    /// is born holding a runtime builtin method closure (premise test
    /// `unborn_call_tests::declared_methods_are_born_builtins`).
    Method,
    /// Declared, and not a method: an accessor, read-only data, `constructor`.
    Other,
}

/// [`DeclaredKey`] of `name` in the declaration `atoms` (a layout's
/// `ATOMS`). Reads the declaration only: no program definition of the
/// layout is needed. Allocation-free.
pub(crate) fn declared_key(atoms: &[LayoutAtom], name: &[u8]) -> DeclaredKey {
    let hash = atom_hash(name);
    for &(atom, atom_hash, attrs, _) in atoms {
        // SAFETY: a declaration's atoms are static image atoms.
        if atom_hash != hash
            || unsafe { crate::object::layout_desc::atom_bytes(atom) } != Some(name)
        {
            continue;
        }
        return if attrs == BUILTIN_METHOD && name != b"constructor" {
            DeclaredKey::Method
        } else {
            DeclaredKey::Other
        };
    }
    DeclaredKey::Absent
}

/// Does a declared key of `atoms` make its layout carry descriptors
/// (`layout_desc::layout_key_declares_descriptor`)?
pub(crate) const fn atoms_declare_descriptor(atoms: &[LayoutAtom]) -> bool {
    let mut i = 0;
    while i < atoms.len() {
        if crate::object::layout_desc::layout_key_declares_descriptor(atoms[i].2) {
            return true;
        }
        i += 1;
    }
    false
}

#[cfg(any(test, feature = "test-layout-descriptors"))]
const fn layout_keys<const N: usize>(atoms: [LayoutAtom; N]) -> [PerryLayoutKey; N] {
    let mut keys = [const {
        PerryLayoutKey {
            atom: std::ptr::null(),
            slot: 0,
            attrs: 0,
            _pad: 0,
            off: crate::object::layout_desc::layout_key_off(0_u32),
        }
    }; N];
    let mut taken = [false; N];
    let mut i = 0;
    while i < N {
        let slot = match atoms[i].3 {
            Some(slot) => slot,
            None => i as u32,
        };
        // Storage slots are a permutation of the key positions.
        assert!((slot as usize) < N && !taken[slot as usize]);
        taken[slot as usize] = true;
        keys[i] = PerryLayoutKey {
            atom: atoms[i].0,
            slot,
            attrs: atoms[i].2,
            _pad: 0,
            off: crate::object::layout_desc::layout_key_off(slot),
        };
        i += 1;
    }
    keys
}

#[cfg(any(test, feature = "test-layout-descriptors"))]
const fn layout_index_size(keys: usize) -> usize {
    (keys * 2).next_power_of_two()
}

#[cfg(any(test, feature = "test-layout-descriptors"))]
const fn layout_index<const N: usize>(atoms: &[LayoutAtom]) -> [u32; N] {
    assert!(N == layout_index_size(atoms.len()));
    let mut index = [u32::MAX; N];
    let mut i = 0;
    while i < atoms.len() {
        let mut bucket = atoms[i].1 as usize & (N - 1);
        while index[bucket] != u32::MAX {
            bucket = (bucket + 1) & (N - 1);
        }
        index[bucket] = i as u32;
        i += 1;
    }
    index
}

pub(super) mod key_seal {
    pub trait Sealed {}
}

// Optional attribute bytes support the non-default checked contracts; the
// family/variant are carried contract facts. The key order is the
// enumeration order; `ATOM @ slot` stores a key in another slot (default:
// its position). Padding and probing data are computed, including the
// one-bucket empty layout; the index holds key positions.
macro_rules! runtime_layout {
    // Realm ownership is build-time birth data. The runtime consumes the
    // same descriptor declaration; no owner table is emitted into programs.
    ($name:ident, untyped, $($args:tt)*) => {
        runtime_layout!(@layout untyped, $name, $($args)*);
    };
    ($name:ident, $($args:tt)*) => {
        runtime_layout!(@layout typed, $name, $($args)*);
    };
    // `chain_image = ROW`: the layout carries chain image row `ROW` of
    // `builtin_chain_image` (CHAINIMG). The compiler emits the reference in
    // the layout's descriptor (`PerryLayoutDesc::chain_image`), so the row is
    // linked into a program exactly when its realm reaches the layout.
    (@layout $mode:ident, $name:ident, $family:expr_2021, $variant:expr_2021, $proto:expr_2021,
        [$($keys:tt)*] $(, realm = [$($owner:literal),* $(,)?])? $(, chain_image = $row:ident)?) => {
        runtime_layout!(@layout $mode, $name, kind = 0, $family, $variant, $proto, [$($keys)*] $(, chain_image = $row)?);
    };
    (@layout $mode:ident, $name:ident, kind = $kind:expr_2021, $family:expr_2021, $variant:expr_2021, $proto:expr_2021,
        [$($keys:tt)*] $(, realm = [$($owner:literal),* $(,)?])? $(, chain_image = $row:ident)?) => {
        runtime_layout!(@descriptor $mode, $name, $kind, $family, $variant, $proto, [$($keys)*], [$($keys)*], [$($row)?]);
    };
    (@chain_image) => { std::ptr::null() };
    (@chain_image $row:ident) => {
        (&raw const crate::object::builtin_chain_image::$row).cast::<core::ffi::c_void>()
    };
    (@attrs) => { 0 };
    (@attrs $attrs:expr_2021) => { $attrs };
    // Accessor halves are layout facts even before the pair is populated.
    (@entry_attrs [(accessor($($side:ident = $path:literal),+))] $($attrs:expr_2021)?) => {
        runtime_layout!(@attrs $($attrs)?) | crate::codegen_abi::LAYOUT_KEY_ACCESSOR
            $(| runtime_layout!(@half $side))+
    };
    (@entry_attrs [$($ty:tt)?] $($attrs:expr_2021)?) => { runtime_layout!(@attrs $($attrs)?) };
    (@make_half get $get:ident $set:ident) => { $get() };
    (@make_half set $get:ident $set:ident) => { $set() };
    (@descriptor get $get:ident) => {
        $crate::object::AccessorDescriptor { get: runtime_layout!(@closure_bits $get), set: 0 }
    };
    (@descriptor set $set:ident) => {
        $crate::object::AccessorDescriptor { get: 0, set: runtime_layout!(@closure_bits $set) }
    };
    (@descriptor get $get:ident, set $set:ident) => {
        $crate::object::AccessorDescriptor {
            get: runtime_layout!(@closure_bits $get),
            set: runtime_layout!(@closure_bits $set),
        }
    };
    (@descriptor set $set:ident, get $get:ident) => {
        $crate::object::AccessorDescriptor {
            set: runtime_layout!(@closure_bits $set),
            get: runtime_layout!(@closure_bits $get),
        }
    };
    (@closure_bits $side:ident) => {
        $side.with_mut_ptr::<$crate::closure::ClosureHeader, _>(|p|
            $crate::value::js_nanbox_pointer(p as i64).to_bits())
    };
    (@half get) => { crate::codegen_abi::LAYOUT_KEY_HAS_GET };
    (@half set) => { crate::codegen_abi::LAYOUT_KEY_HAS_SET };
    (@slot) => { None };
    (@slot $slot:expr_2021) => { Some($slot) };
    // A typed key (`ATOM: (operand) @ slot`) is a `LayoutKey` of the layout,
    // named after its atom (a type: the atom's static keeps its value
    // name); its writers take the declared type (`slot_value`).
    (@key $atom:ident, $slot:expr_2021, $ty:ty) => {
        #[allow(non_camel_case_types, dead_code)]
        pub struct $atom {}
        impl $crate::object::runtime_layouts::key_seal::Sealed for $atom {}
        impl $crate::object::slot_value::LayoutKey for $atom {
            const SLOT: u32 = $slot;
            type Value = $ty;
        }
    };
    (@keys $mode:ident,) => {};
    (@keys $mode:ident, ,) => {};
    (@storage_slot $atom:ident) => { KeyPosition::$atom as u32 };
    (@storage_slot $atom:ident @ $slot:expr_2021) => { $slot };
    (@keys $mode:ident, $atom:ident : $ty:tt $(@ $slot:expr_2021)? => PAYLOAD_SLOT, $($rest:tt)*) => {
        compile_error!(concat!("PAYLOAD_SLOT already declares the value type of ", stringify!($atom)));
    };
    (@keys $mode:ident, $atom:ident $(@ $slot:expr_2021)? => PAYLOAD_SLOT, $($rest:tt)*) => {
        runtime_layout!(@key $atom, runtime_layout!(@storage_slot $atom $(@ $slot)?), $crate::native_payload::PayloadCell);
        runtime_layout!(@keys $mode, $($rest)*);
    };
    (@keys $mode:ident, $atom:ident : (field(arg($n:literal), $name:ident) | $($other:tt)+) $(@ $slot:expr_2021)? $(=> $attrs:expr_2021)?, $($rest:tt)*) => {
        runtime_layout!(@key $atom, runtime_layout!(@storage_slot $atom $(@ $slot)?),
            $crate::object::slot_value::Or<
                $crate::object::slot_value::ArgumentProperty<$n, $atom>,
                $crate::object::slot_value::slot_ty!($($other)+)
            >);
        impl $crate::object::slot_value::ArgumentKey for $atom {
            const NAME: &'static [u8] = stringify!($name).as_bytes();
        }
        runtime_layout!(@keys $mode, $($rest)*);
    };
    // `or(field(arg(N), name), default)`: the argument's property when it
    // is truthy, else the default (ECMAScript `||`): the same writer type.
    (@keys $mode:ident, $atom:ident : (or(field(arg($n:literal), $name:ident), $($other:tt)+)) $(@ $slot:expr_2021)? $(=> $attrs:expr_2021)?, $($rest:tt)*) => {
        runtime_layout!(@key $atom, runtime_layout!(@storage_slot $atom $(@ $slot)?),
            $crate::object::slot_value::Or<
                $crate::object::slot_value::ArgumentProperty<$n, $atom>,
                $crate::object::slot_value::slot_ty!($($other)+)
            >);
        impl $crate::object::slot_value::ArgumentKey for $atom {
            const NAME: &'static [u8] = stringify!($name).as_bytes();
        }
        runtime_layout!(@keys $mode, $($rest)*);
    };
    (@keys $mode:ident, $atom:ident : (accessor($($side:ident = $path:literal),+)) $(@ $slot:expr_2021)? $(=> $attrs:expr_2021)?, $($rest:tt)*) => {
        runtime_layout!(@key $atom, runtime_layout!(@storage_slot $atom $(@ $slot)?),
            $crate::object::slot_value::slot_ty!(accessor($($side = $path),+)));
        impl $atom {
            /// Allocate just the declared halves. Keep them rooted until the
            /// holder edit calls the typed writer, even if it moves the holder.
            #[allow(dead_code, unused_variables)]
            pub(crate) unsafe fn with_rooted_pair<'scope>(
                get: &dyn Fn() -> $crate::gc::RuntimeHandle<'scope>,
                set: &dyn Fn() -> $crate::gc::RuntimeHandle<'scope>,
                install: &dyn Fn($crate::object::AccessorDescriptor, $crate::object::PropertyAttrs,
                    &dyn Fn(*mut $crate::object::ObjectHeader)),
            ) {
                $(let $side = runtime_layout!(@make_half $side get set);)+
                let descriptor = runtime_layout!(@descriptor $($side $side),+);
                let attrs = $crate::object::PropertyAttrs {
                    bits: $crate::object::key_attrs::entry_to_attr_bits(runtime_layout!(@attrs $($attrs)?)),
                };
                install(descriptor, attrs, &|object| {
                    runtime_layout!(@install_pair object; []; $($side),+);
                });
            }
            /// Initialize this accessor on a fresh instance of its layout.
            /// The receiver and the supplied closure pointers must be live.
            pub(crate) unsafe fn install_pair(
                object: *mut $crate::object::ObjectHeader,
                $($side: *mut $crate::closure::ClosureHeader),+
            ) {
                let _no_move = $crate::gc::GcSuppressScope::new();
                let pair = runtime_layout!(@pair $($side),+);
                $crate::object::slot_value::init_key::<Self>(object, pair);
            }
        }
        runtime_layout!(@keys $mode, $($rest)*);
    };
    (@install_pair $object:ident; [$($done:ident),+];) => {
        Self::install_pair($object, $($done),+)
    };
    (@install_pair $object:ident; [$($done:ident),*]; $head:ident $(, $tail:ident)*) => {
        $head.with_mut_ptr::<$crate::closure::ClosureHeader, _>(|$head| {
            runtime_layout!(@install_pair $object; [$($done,)* $head]; $($tail),*)
        })
    };
    (@pair $get:ident, $set:ident) => {
        runtime_layout!(@ordered_pair [$get, $set] $get, $set)
    };
    (@ordered_pair [get, set] $g:ident, $s:ident) => { $crate::object::accessor_pair::LayoutPair::both($g, $s) };
    (@ordered_pair [set, get] $s:ident, $g:ident) => { $crate::object::accessor_pair::LayoutPair::both($g, $s) };
    (@pair $side:ident) => { $crate::object::accessor_pair::LayoutPair::$side($side) };
    (@keys $mode:ident, $atom:ident : $ty:tt $(@ $slot:expr_2021)? $(=> $attrs:expr_2021)?, $($rest:tt)*) => {
        runtime_layout!(@key $atom, runtime_layout!(@storage_slot $atom $(@ $slot)?), $crate::object::slot_value::slot_ty! $ty);
        runtime_layout!(@keys $mode, $($rest)*);
    };
    (@keys untyped, $atom:ident $(@ $slot:expr_2021)? $(=> $attrs:expr_2021)?, $($rest:tt)*) => {
        runtime_layout!(@key $atom, runtime_layout!(@storage_slot $atom $(@ $slot)?),
            $crate::object::slot_value::Untyped);
        runtime_layout!(@keys untyped, $($rest)*);
    };
    (@keys typed, $atom:ident $($rest:tt)*) => {
        compile_error!(concat!("runtime layout key ", stringify!($atom), " needs a value type"));
    };
    // Bulk construction is available only while every slot is untyped.
    // Consuming an entry at a time also excludes an implicit native cell.
    (@record_api $name:ident untyped, $atom:ident $(@ $slot:expr_2021)? => PAYLOAD_SLOT, $($rest:tt)*) => {};
    (@record_api $name:ident untyped, $atom:ident $(@ $slot:expr_2021)? $(=> $attrs:expr_2021)?, $($rest:tt)*) => {
        runtime_layout!(@record_api $name untyped, $($rest)*);
    };
    (@record_api $name:ident untyped, ,) => { runtime_layout!(@record_api $name untyped,); };
    (@record_api $name:ident untyped,) => {
        #[allow(dead_code)]
        pub(crate) unsafe fn record_builder(fields: &[std::cell::UnsafeCell<f64>; SLOT_COUNT])
            -> $crate::object::runtime_layouts::RuntimeRecordBuilder<'_>
        {
            unsafe { $crate::object::runtime_layouts::RuntimeRecordBuilder::new(desc(), fields) }
        }
        runtime_layout!(@bulk_birth $name);
    };
    // Empty layouts have no data slots to fill.
    (@record_api $name:ident typed, ,) => { runtime_layout!(@bulk_birth $name); };
    (@record_api $name:ident $mode:ident, $($other:tt)*) => {};
    (@bulk_birth $name:ident) => {
        #[allow(dead_code)]
        /// Allocate a record with each untyped data slot present and undefined.
        #[unsafe(export_name = concat!("perry_alloc_record_", stringify!($name)))]
        pub extern "C" fn alloc_record() -> *mut $crate::object::ObjectHeader {
            unsafe { $crate::object::runtime_layouts::perry_alloc_runtime_record(desc()) }
        }
        #[allow(dead_code)]
        /// # Safety
        /// Every input word must be a live NaN-boxed value.
        pub unsafe fn build_record(values: &mut [f64; SLOT_COUNT]) -> *mut $crate::object::ObjectHeader {
            // The input has one cell per declared physical slot.
            unsafe { $crate::object::runtime_layouts::perry_build_runtime_record(desc(), values.as_mut_ptr()) }
        }
    };
    // A dense record of definite undefined data keys has exactly one birth
    // image. Generate its writer only while all entries have that type.
    (@preset $($atom:ident : (prim(undefined))),+ $(,)?) => {
        pub(crate) fn build_undefined() -> *mut $crate::object::ObjectHeader {
            use $crate::object::slot_value::{SlotValue, Undef};
            let mut values = [Undef.bits(); SLOT_COUNT];
            // The declaration orders the dense physical slots and fixes the
            // buffer length. The record allocator roots the buffer.
            unsafe { $crate::object::runtime_layouts::perry_build_runtime_record(desc(), values.as_mut_ptr()) }
        }
    };
    (@preset $($other:tt)*) => {};
    // `kind`: the layout's `ShapeObjectKind` code (an ordinary-family kind).
    // The declaration is the one source of the layout's facts. The compiler
    // reads it (perry-runtime-manifest) and emits the descriptor and its key
    // list into each program whose realm reaches the layout, under the
    // direct symbol `perry_runtime_layout_<NAME>` (DESIGN §3.2 item 9). The
    // runtime retains no descriptor: a birth reaches its layout through
    // `<NAME>::desc()`, a weak reference to that symbol. Tests, which link
    // no program, expand the same declaration into a definition of their own
    // (item 10): `image_keys` null, so their births take the heap-list path.
    (@descriptor $mode:ident, $name:ident, $kind:expr_2021, $family:expr_2021, $variant:expr_2021, $proto:expr_2021, [$($keys:tt)*], [$($atom:ident $(: $ty:tt)? $(@ $slot:expr_2021)? $(=> $attrs:expr_2021)?),* $(,)?], [$($row:ident)?]) => {
        #[allow(non_snake_case)]
        pub mod $name {
            use super::*;
            #[allow(dead_code, non_camel_case_types)]
            enum KeyPosition { $($atom),* }
            runtime_layout!(@keys $mode, $($keys)*,);
            runtime_layout!(@preset $($keys)*);
            runtime_layout!(@record_api $name $mode, $($keys)*,);
            pub(crate) const ATOMS: &[LayoutAtom] = &[$((std::ptr::addr_of!($atom), $atom.hash, runtime_layout!(@entry_attrs [$($ty)?] $($attrs)?), runtime_layout!(@slot $($slot)?))),*];
            pub const SLOT_COUNT: usize = ATOMS.len();
            /// The layout's fixed native word (`perry_abi::native_layout_word`):
            /// sites compare against it as a constant, defined or not.
            pub const WORD: u32 = crate::object::runtime_layouts::runtime_layout_word(stringify!($name));
            /// The `GcHeader._reserved` facts a birth on this layout carries
            /// (`layout_birth_facts`), a constant of this declaration: its
            /// kind, integrity 0 and its keys' attributes.
            #[allow(dead_code)]
            pub(crate) const BIRTH_FACTS: u16 = crate::object::layout_desc::layout_birth_facts_of(
                $kind,
                0,
                crate::object::runtime_layouts::atoms_declare_descriptor(ATOMS),
            );
            #[cfg(any(test, feature = "test-layout-descriptors"))]
            pub(super) static KEYS: [PerryLayoutKey; SLOT_COUNT] =
                layout_keys([$((std::ptr::addr_of!($atom), $atom.hash, runtime_layout!(@entry_attrs [$($ty)?] $($attrs)?), runtime_layout!(@slot $($slot)?))),*]);
            #[cfg(any(test, feature = "test-layout-descriptors"))]
            pub(super) static INDEX: [u32; layout_index_size(SLOT_COUNT)] = layout_index(ATOMS);
            #[cfg(not(any(test, feature = "test-layout-descriptors")))]
            unsafe extern "C" {
                #[linkage = "extern_weak"]
                #[link_name = concat!("perry_runtime_layout_", stringify!($name))]
                static DEFINITION: *mut PerryLayoutDesc;
            }
            // ELF: the reference is program-internal. A hidden undefined weak
            // symbol resolves at link time, to the program's descriptor or to
            // null: no dynamic symbol, no load-time lookup in ld.so, and no
            // shared object can interpose a descriptor. (Default visibility
            // made each unresolved reference an R_X86_64_GLOB_DAT relocation
            // that ld.so looked up by name at every startup.)
            #[cfg(all(not(any(test, feature = "test-layout-descriptors")), unix, not(target_vendor = "apple")))]
            core::arch::global_asm!(concat!(
                ".weak perry_runtime_layout_", stringify!($name),
                "\n.hidden perry_runtime_layout_", stringify!($name)
            ));
            // The declaration is the producer's source and is checked here at
            // compile time; a layout only tests birth still has its facts read.
            const _: (
                &[LayoutAtom],
                usize,
                u32,
                fn() -> *mut PerryLayoutDesc,
            ) = (ATOMS, SLOT_COUNT, WORD, desc);
            const _: () = {
                let _: (u8, u32, u16) = ($kind, $family, $variant);
                let _ = $proto;
            };
            // The birth path classifies a runtime layout by its row
            // (`registration::is_runtime_layout_word`): a declared word
            // outside the band would be born with no shape installed.
            const _: () = assert!(
                WORD & crate::codegen_abi::LAYOUT_TAG != 0
                    && crate::codegen_abi::LayoutWord(WORD).row().0
                        < crate::object::runtime_layouts::RUNTIME_LAYOUT_ROWS,
                "a runtime layout word lies outside the runtime layout rows"
            );
            /// The descriptor a birth of this layout names. A program whose
            /// realm does not reach the layout carries no definition, and a
            /// birth there aborts naming the layout.
            #[inline(always)]
            pub fn desc() -> *mut PerryLayoutDesc {
                #[cfg(not(any(test, feature = "test-layout-descriptors")))]
                {
                    let desc = definition();
                    if desc.is_null() {
                        crate::object::runtime_layouts::undefined_runtime_layout(stringify!($name));
                    }
                    desc
                }
                #[cfg(any(test, feature = "test-layout-descriptors"))]
                {
                    definition()
                }
            }
            /// Whether this program defines the layout (its realm reaches
            /// it). A birth that may run in a program without it asks first
            /// and takes another path instead of aborting in [`desc`].
            #[inline(always)]
            #[allow(dead_code)]
            pub fn defined() -> bool {
                !definition().is_null()
            }
            /// The layout symbol's address, or null when the program does
            /// not define it.
            #[cfg(not(target_os = "windows"))]
            #[inline(always)]
            fn definition() -> *mut PerryLayoutDesc {
                #[cfg(not(any(test, feature = "test-layout-descriptors")))]
                {
                    // SAFETY: an extern_weak static reads as the symbol's
                    // address, or null when the program does not define it.
                    unsafe { DEFINITION }
                }
                #[cfg(any(test, feature = "test-layout-descriptors"))]
                {
                    std::ptr::addr_of_mut!(super::$name)
                }
            }
            // COFF: LLVM lowers an undefined extern_weak reference, in each
            // object that makes one, to a weak external whose default
            // (`.weak.<symbol>.default.<a symbol of that object>`) is unique
            // to the object, and MSVC link.exe rejects two weak externals of
            // one symbol with different defaults (LNK1227). An inlined
            // `desc()` made one per object that births the layout, here and
            // in every crate that inlines it. So on Windows exactly one object
            // reads the symbol: this reader, which every birth calls. Wrapper
            // crates call it by its C name (perry-ffi `runtime_layouts`).
            // `black_box`: the address is a link-time constant, which LLVM
            // would propagate into the callers of a function that returns it,
            // and ThinLTO copies those into the wrappers' objects.
            #[cfg(target_os = "windows")]
            #[inline(never)]
            #[unsafe(export_name = concat!("perry_layout_reader_", stringify!($name)))]
            extern "C" fn definition() -> *mut PerryLayoutDesc {
                #[cfg(not(any(test, feature = "test-layout-descriptors")))]
                {
                    // SAFETY: as above.
                    std::hint::black_box(unsafe { DEFINITION })
                }
                #[cfg(any(test, feature = "test-layout-descriptors"))]
                {
                    std::ptr::addr_of_mut!(super::$name)
                }
            }
        }
        /// Test-only definition of the declared layout (DESIGN §3.2 item 10).
        #[cfg(any(test, feature = "test-layout-descriptors"))]
        #[unsafe(export_name = concat!("perry_runtime_layout_", stringify!($name)))]
        pub static mut $name: PerryLayoutDesc = PerryLayoutDesc {
            image_keys: std::ptr::null_mut(),
            shape_id: std::sync::atomic::AtomicU32::new(0),
            gc_plan: perry_abi::layout_gc_plan($name::SLOT_COUNT as u32, 0),
            family: $family, variant: $variant, kind: $kind, integrity: 0,
            slot_count: $name::SLOT_COUNT as u32,
            layout_id: $name::WORD,
            rep: 0, proto: $proto, keys: $name::KEYS.as_ptr(),
            key_count: $name::SLOT_COUNT as u32,
            index_mask: (layout_index_size($name::SLOT_COUNT) - 1) as u32,
            index: $name::INDEX.as_ptr(),
            class_id: 0, parent_class_id: 0, methods: std::ptr::null(),
            gc_header_word: crate::object::layout_desc::layout_gc_header_word($name::SLOT_COUNT as u32),
            chain_image: runtime_layout!(@chain_image $($row)?),
            _tail_pad: [0; crate::object::layout_desc::LAYOUT_DESC_TAIL_PAD],
        };
    };
}

/// Present exactly when the test-only layout definitions are compiled in.
/// The realm link-graph gate (`scripts/check/realm_wgraph_gate.py`) asserts that a
/// release program never carries it.
#[cfg(any(test, feature = "test-layout-descriptors"))]
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[unsafe(no_mangle)]
pub static perry_test_layout_descriptors: u8 = 1;

/// A birth of a runtime layout the program's realm does not reach: the
/// compiler emitted no definition, so this is a reach bug, never a fallback.
#[cfg(not(any(test, feature = "test-layout-descriptors")))]
#[cold]
#[inline(never)]
pub(crate) fn undefined_runtime_layout(name: &'static str) -> ! {
    // Through `raw_stderr`, not `eprintln!`: layout derivation sits under GC
    // leaves (`perry_family_run_admits`), whose graph must not hold `core::fmt`
    // or an `io::Error` drop.
    crate::raw_stderr::Line::new()
        .str("Perry internal error: runtime layout ")
        .str(name)
        .str(" is born, but the program's realm does not reach it")
        .emit();
    std::process::abort()
}

/// The runtime prototypes runtime layouts name (object model §3.6), each a
/// family whose serial is its reserved intrinsic one. The runtime gives the
/// prototype that serial when it builds it.
macro_rules! runtime_prototype_family {
    ($($name:ident = $serial:ident),* $(,)?) => {$(
        pub(crate) static mut $name: crate::object::layout_desc::PerryProtoFamily =
            crate::object::layout_desc::PerryProtoFamily { serial: crate::closure::shape::$serial, image_prototype: std::ptr::null() };
    )*};
}
runtime_prototype_family!(
    URL_PROTO_FAMILY = INTRINSIC_SERIAL_URL,
    READABLE_STATE_PROTO_FAMILY = INTRINSIC_SERIAL_READABLE_STATE,
    WRITABLE_STATE_PROTO_FAMILY = INTRINSIC_SERIAL_WRITABLE_STATE,
    TIMEOUT_PROTO_FAMILY = INTRINSIC_SERIAL_TIMEOUT,
    IMMEDIATE_PROTO_FAMILY = INTRINSIC_SERIAL_IMMEDIATE,
    URL_SEARCH_PARAMS_PROTO_FAMILY = INTRINSIC_SERIAL_URL_SEARCH_PARAMS,
);

include!("runtime_layouts/records.rs");
include!("runtime_layouts/ascii_chars.rs");

/// The qualified private keys of the runtime's intrinsic slots
/// (`private_storage_spelling(0, 0, name)`), as static atoms. A builtin's
/// brand read (`IntrinsicPrivateReadSite`) compares this one key word against
/// the receiver's layout: no spelling is built, hashed or looked up per read.
pub(crate) mod intrinsic_private_atoms {
    use super::*;
    runtime_atom!(
        WORKER_ID,
        "#<perry:private-value:0:@0:[[WorkerId]]>",
        "233c70657272793a707269766174652d76616c75653a303a40303a5b5b576f726b657249645d5d3e"
    );
    runtime_atom!(
        BROADCAST_CHANNEL_ID,
        "#<perry:private-value:0:@0:[[BroadcastChannelId]]>",
        "233c70657272793a707269766174652d76616c75653a303a40303a5b5b42726f6164636173744368616e6e656c49645d5d3e"
    );
    runtime_atom!(
        BROADCAST_CHANNEL_NAME,
        "#<perry:private-value:0:@0:[[BroadcastChannelName]]>",
        "233c70657272793a707269766174652d76616c75653a303a40303a5b5b42726f6164636173744368616e6e656c4e616d655d5d3e"
    );
    runtime_atom!(
        BROADCAST_CHANNEL_CLOSED,
        "#<perry:private-value:0:@0:[[BroadcastChannelClosed]]>",
        "233c70657272793a707269766174652d76616c75653a303a40303a5b5b42726f6164636173744368616e6e656c436c6f7365645d5d3e"
    );
    runtime_atom!(
        MESSAGE_PORT_ID,
        "#<perry:private-value:0:@0:[[MessagePortId]]>",
        "233c70657272793a707269766174652d76616c75653a303a40303a5b5b4d657373616765506f727449645d5d3e"
    );
    runtime_atom!(
        REGEXP_MATCHER,
        "#<perry:private-value:0:@0:[[RegExpMatcher]]>",
        "233c70657272793a707269766174652d76616c75653a303a40303a5b5b5265674578704d6174636865725d5d3e"
    );
    // A sync generator instance's resume record (`generator_state`).
    runtime_atom!(
        GENERATOR_STATE,
        "#<perry:private-value:0:@0:[[GeneratorState]]>",
        "233c70657272793a707269766174652d76616c75653a303a40303a5b5b47656e657261746f7253746174655d5d3e"
    );
    // A generator function's original prototype, in its bag
    // (`closure::props`).
    runtime_atom!(
        GENERATOR_PROTOTYPE,
        "#<perry:private-value:0:@0:[[GeneratorPrototype]]>",
        "233c70657272793a707269766174652d76616c75653a303a40303a5b5b47656e657261746f7250726f746f747970655d5d3e"
    );
    #[cfg(test)]
    runtime_atom!(
        COLD_STORE,
        "#<perry:private-value:0:@0:coldStore>",
        "233c70657272793a707269766174652d76616c75653a303a40303a636f6c6453746f72653e"
    );
}
include!("runtime_layouts/builtin_prototypes.rs");
include!("runtime_layouts/family_prototypes.rs");
include!("runtime_layouts/typed_array_prototypes.rs");
include!("runtime_layouts/node_prototypes.rs");
include!("runtime_layouts/node_prototype_birth.rs");

/// `child_process.spawnSync`'s result. Node gives it `error` first, and only
/// when the spawn failed: the key is an optional member (object model §3.2),
/// so a successful run leaves its slot holding the hole and the key is absent
/// (`key_view`). Every other member is always present.
mod spawn_sync_result {
    use super::record_atoms::*;
    use super::*;
    runtime_atom!(SPAWN_SYNC_ATOM_ERROR, "error", "6572726f72");
    runtime_atom!(SPAWN_SYNC_ATOM_OUTPUT, "output", "6f7574707574");
    runtime_atom!(SPAWN_SYNC_ATOM_PID, "pid", "706964");
    runtime_atom!(SPAWN_SYNC_ATOM_STDOUT, "stdout", "7374646f7574");
    runtime_atom!(SPAWN_SYNC_ATOM_STDERR, "stderr", "737464657272");
    runtime_layout!(SPAWN_SYNC_RESULT, untyped, 0x5350_5359, 0, crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
        SPAWN_SYNC_ATOM_ERROR => crate::object::key_attrs::ENTRY_OPTIONAL,
        RECORD_ATOM_88,
        RECORD_ATOM_189,
        SPAWN_SYNC_ATOM_OUTPUT,
        SPAWN_SYNC_ATOM_PID,
        SPAWN_SYNC_ATOM_STDOUT,
        SPAWN_SYNC_ATOM_STDERR,
    ], realm = ["node:child_process.spawnSync"]);
    /// The slots of [`SPAWN_SYNC_RESULT`].
    pub(crate) mod spawn_sync_slot {
        pub(crate) const ERROR: u32 = 0;
        pub(crate) const STATUS: u32 = 1;
        pub(crate) const SIGNAL: u32 = 2;
        pub(crate) const OUTPUT: u32 = 3;
        pub(crate) const PID: u32 = 4;
        pub(crate) const STDOUT: u32 = 5;
        pub(crate) const STDERR: u32 = 6;
    }
}
pub use spawn_sync_result::SPAWN_SYNC_RESULT;
pub(crate) use spawn_sync_result::spawn_sync_slot;

/// `util.parseArgs`'s result. Node builds `{ values, positionals }` and adds
/// `tokens` last when the config asks for them: one layout whose `tokens` is
/// an optional member (object model §3.2), so without `tokens: true` its slot
/// keeps the hole and the key is absent (`key_view`). It stays an ordinary,
/// mutable object of `Object.prototype`. The config and option-descriptor
/// names parseArgs reads are image atoms as well: a read by one of them
/// probes the atom table and never mints a name.
mod parse_args_result {
    use super::*;
    runtime_atom!(
        PARSE_ARGS_ATOM_POSITIONALS,
        "positionals",
        "706f736974696f6e616c73"
    );
    runtime_atom!(PARSE_ARGS_ATOM_TOKENS, "tokens", "746f6b656e73");
    runtime_atom!(PARSE_ARGS_ATOM_ARGS, "args", "61726773");
    runtime_atom!(PARSE_ARGS_ATOM_OPTIONS, "options", "6f7074696f6e73");
    runtime_atom!(PARSE_ARGS_ATOM_STRICT, "strict", "737472696374");
    runtime_atom!(
        PARSE_ARGS_ATOM_ALLOW_POSITIONALS,
        "allowPositionals",
        "616c6c6f77506f736974696f6e616c73"
    );
    runtime_atom!(
        PARSE_ARGS_ATOM_ALLOW_NEGATIVE,
        "allowNegative",
        "616c6c6f774e65676174697665"
    );
    runtime_atom!(reuse PARSE_ARGS_ATOM_TYPE, "type", "74797065");
    runtime_atom!(PARSE_ARGS_ATOM_SHORT, "short", "73686f7274");
    runtime_atom!(PARSE_ARGS_ATOM_MULTIPLE, "multiple", "6d756c7469706c65");
    runtime_atom!(PARSE_ARGS_ATOM_DEFAULT, "default", "64656661756c74");
    runtime_layout!(PARSE_ARGS_RESULT, untyped, 0x5041_5241, 0, crate::object::layout_desc::LAYOUT_PROTO_OBJECT, [
        BP_ATOM_VALUES,
        PARSE_ARGS_ATOM_POSITIONALS,
        PARSE_ARGS_ATOM_TOKENS => crate::object::key_attrs::ENTRY_OPTIONAL,
    ], realm = ["node:sys.parseArgs"]);
    /// The slots of [`PARSE_ARGS_RESULT`].
    pub(crate) mod parse_args_slot {
        pub(crate) const VALUES: u32 = 0;
        pub(crate) const POSITIONALS: u32 = 1;
        pub(crate) const TOKENS: u32 = 2;
    }
}
pub use parse_args_result::PARSE_ARGS_RESULT;
pub(crate) use parse_args_result::{
    PARSE_ARGS_ATOM_ALLOW_NEGATIVE, PARSE_ARGS_ATOM_ALLOW_POSITIONALS, PARSE_ARGS_ATOM_ARGS,
    PARSE_ARGS_ATOM_DEFAULT, PARSE_ARGS_ATOM_MULTIPLE, PARSE_ARGS_ATOM_OPTIONS,
    PARSE_ARGS_ATOM_SHORT, PARSE_ARGS_ATOM_STRICT, PARSE_ARGS_ATOM_TOKENS, PARSE_ARGS_ATOM_TYPE,
    parse_args_slot,
};

/// A dgram socket's `'message'` event `rinfo`: node builds it as the literal
/// `{ address, family, port, size }`, so it is born on that final shape in one
/// allocation and its values are stored by slot. It stays an ordinary,
/// mutable object of `Object.prototype`. The family is one of two static
/// atoms; the address is a fresh string per message, as in node.
mod dgram_rinfo {
    use super::record_atoms::*;
    use super::*;
    runtime_atom!(DGRAM_ATOM_IPV4, "IPv4", "49507634");
    runtime_atom!(DGRAM_ATOM_IPV6, "IPv6", "49507636");
    runtime_layout!(
        DGRAM_RINFO,
        untyped,
        0x4447_5249,
        0,
        crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
        [RECORD_ATOM_4, RECORD_ATOM_17, RECORD_ATOM_8, RECORD_ATOM_26,],
        realm = ["node:dgram", "node:dgram.createSocket", "node:dgram.Socket"]
    );
    /// The slots of [`DGRAM_RINFO`], in node's key order.
    pub(crate) mod dgram_rinfo_slot {
        pub(crate) const ADDRESS: usize = 0;
        pub(crate) const FAMILY: usize = 1;
        pub(crate) const PORT: usize = 2;
        pub(crate) const SIZE: usize = 3;
    }
    /// The static `"IPv4"` / `"IPv6"` atom string.
    pub(crate) fn family_atom(ipv6: bool) -> *const StringHeader {
        if ipv6 {
            DGRAM_ATOM_IPV6.string
        } else {
            DGRAM_ATOM_IPV4.string
        }
    }
}
pub use dgram_rinfo::DGRAM_RINFO;
pub(crate) use dgram_rinfo::{dgram_rinfo_slot, family_atom as dgram_family_atom};

/// Allocate a fixed record with every declared property present, including undefined values.
///
/// # Safety
/// `desc` is a registered descriptor of this binary's fixed runtime records.
#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn perry_alloc_runtime_record(
    desc: *const PerryLayoutDesc,
) -> *mut super::ObjectHeader {
    let object = super::layout_desc::perry_alloc_layout(desc);
    let fields = crate::meta_slots_of!(crate::meta_obj_runtime_born!(object));
    // GC_STORE_AUDIT(INIT): unpublished record; undefined words have no managed edges.
    for slot in 0..(*desc).slot_count as usize {
        *fields.add(slot) = crate::value::TAG_UNDEFINED;
    }
    object
}

// A hygienic stack binding for each builder, sized by its declaration.
macro_rules! runtime_record {
    ($object:ident, $desc:ident) => {
        let fields = [const { std::cell::UnsafeCell::new(f64::from_bits(crate::value::TAG_UNDEFINED)) };
            crate::object::runtime_layouts::$desc::SLOT_COUNT];
        // The stack cells start as valid undefined words and stay rooted
        // through the lifetime of the borrowed builder.
        let $object = unsafe { crate::object::runtime_layouts::$desc::record_builder(&fields) };
    };
}
pub(crate) use runtime_record;

/// One shared record birth: root the value buffer before allocation, then fill
/// declared slots through the ordinary barrier funnel. Moving GC updates the
/// cells themselves; no copied managed pointer survives allocation.
///
/// # Safety
/// `desc` is registered, and `values` points to `slot_count` writable NaN-boxed
/// words which remain at this address until the call returns.
#[unsafe(no_mangle)]
#[inline(never)]
unsafe extern "C" fn perry_build_runtime_record(
    desc: *const PerryLayoutDesc,
    values: *mut f64,
) -> *mut super::ObjectHeader {
    let roots = crate::gc::RuntimeHandleScope::new();
    let count = (*desc).slot_count as usize;
    let cells = std::slice::from_raw_parts(values.cast::<std::cell::UnsafeCell<f64>>(), count);
    let _cells = roots.root_cells(cells);
    let object = roots.root_raw_mut_ptr(super::layout_desc::perry_alloc_layout(desc));
    for (slot, cell) in cells.iter().enumerate() {
        // The field-store funnel does not allocate or poll the collector.
        object.with_mut_ptr(|object_ptr| {
            super::js_object_set_field(
                object_ptr,
                slot as u32,
                crate::JSValue::from_bits((*cell.get()).to_bits()),
            )
        });
    }
    object.with_mut_ptr(|object_ptr| object_ptr)
}

// These C ABI symbols are also referenced by generated code and native UI
// libraries, outside Rust's call graph. Preserve their emission through
// bitcode linking, but let the final linker discard genuinely unused APIs.
// Unlike image/layout section records, these pointers are never enumerated.
#[used(compiler)]
static KEEP_RUNTIME_RECORD_BUILD: unsafe extern "C" fn(
    *const PerryLayoutDesc,
    *mut f64,
) -> *mut super::ObjectHeader = perry_build_runtime_record;

/// Values are evaluated in caller order into a borrowed, fixed stack buffer.
/// Registering the cells once lets every later allocation rewrite that buffer.
/// The borrow prevents it from moving or being destroyed while rooted.
pub(crate) struct RuntimeRecordBuilder<'a> {
    desc: *const PerryLayoutDesc,
    fields: &'a [std::cell::UnsafeCell<f64>],
    _roots: std::mem::ManuallyDrop<crate::gc::RuntimeHandleScope>,
}

impl<'a> RuntimeRecordBuilder<'a> {
    /// # Safety
    /// `desc` is registered and its slot count equals the buffer length.
    #[inline(never)]
    unsafe fn new(desc: *const PerryLayoutDesc, fields: &'a [std::cell::UnsafeCell<f64>]) -> Self {
        assert_eq!((*desc).slot_count as usize, fields.len());
        let roots = crate::gc::RuntimeHandleScope::new();
        for cell in fields {
            // `runtime_record!` makes the cells a local array of the caller:
            // where the stack is scanned they are read there.
            let _ = roots.root_nanbox_cell(cell);
        }
        Self {
            desc,
            fields,
            _roots: std::mem::ManuallyDrop::new(roots),
        }
    }

    #[inline(never)]
    pub fn set(&self, slot: u32, value: crate::JSValue) {
        unsafe {
            *self.fields[slot as usize].get() = f64::from_bits(value.bits());
        }
    }

    #[inline(never)]
    pub fn get(&self, slot: u32) -> crate::JSValue {
        unsafe { crate::JSValue::from_bits((*self.fields[slot as usize].get()).to_bits()) }
    }

    #[inline(never)]
    pub fn finish(&self) -> *mut super::ObjectHeader {
        unsafe { perry_build_runtime_record(self.desc, self.fields.as_ptr().cast_mut().cast()) }
    }
}

impl Drop for RuntimeRecordBuilder<'_> {
    #[inline(never)]
    fn drop(&mut self) {
        unsafe {
            std::mem::ManuallyDrop::drop(&mut self._roots);
        }
    }
}

#[used(compiler)]
static KEEP_RUNTIME_RECORD_ALLOC: unsafe extern "C" fn(
    *const PerryLayoutDesc,
) -> *mut super::ObjectHeader = perry_alloc_runtime_record;

/// Build the shared fixed image record and its resolved promise for native UI backends.
#[unsafe(no_mangle)]
pub extern "C" fn perry_runtime_image_result(handle: i64, width: f64, height: f64) -> i64 {
    runtime_record!(object, RECORD_U610);
    object.set(0, crate::JSValue::number(handle as f64));
    object.set(1, crate::JSValue::number(width));
    object.set(2, crate::JSValue::number(height));
    object.set(3, crate::JSValue::bool(true));
    crate::promise::js_promise_resolved(crate::value::js_nanbox_pointer(object.finish() as i64))
        as i64
}

#[used(compiler)]
static KEEP_IMAGE_RESULT: extern "C" fn(i64, f64, f64) -> i64 = perry_runtime_image_result;

/// The same object codegen emits for a program literal of this spelling
/// (`string_pool/image.rs`), and under the same symbol, so the program's
/// weak image of a spelling the runtime also names resolves to this one: a
/// property atom (its hash after the NUL-terminated bytes, 8-aligned) that
/// is also program-named, as the program's own image would have been.
#[repr(C, align(8))]
struct ImageString<const N: usize> {
    gc: GcHeader,
    string: StringHeader,
    bytes: [u8; N],
    hash: u64,
}

const fn image<const N: usize>(bytes: [u8; N]) -> ImageString<N> {
    let len = (N - 1) as u32;
    ImageString {
        gc: GcHeader {
            obj_type: crate::gc::GC_TYPE_STRING,
            gc_flags: crate::gc::GC_FLAG_MARKED
                | crate::gc::GC_FLAG_PINNED
                | crate::gc::GC_FLAG_INTERNED,
            _reserved: crate::string::STRING_IMAGE_MARKER,
            size: crate::string::image_string_gc_size(len) as u32,
        },
        string: StringHeader {
            utf16_len: len,
            byte_len: len,
            capacity: len,
            refcount: 0,
            flags: crate::string::STRING_FLAG_WTF8_VALIDATED | crate::string::IMAGE_ATOM_FLAGS,
        },
        bytes,
        hash: atom_hash_prefix(&bytes, N - 1),
    }
}

pub(crate) const fn atom_hash(bytes: &[u8]) -> u64 {
    atom_hash_prefix(bytes, bytes.len())
}

const fn atom_hash_prefix(bytes: &[u8], len: usize) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut i = 0;
    while i < len {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    hash
}

#[cfg(test)]
#[inline]
pub(crate) unsafe fn layout_id(desc: *const PerryLayoutDesc) -> u32 {
    (*desc).layout_id
}

#[path = "runtime_layouts/literal_atoms.rs"]
mod literal_atoms;
use literal_atoms::ATOM_0;
use literal_atoms::ATOM_1;
use literal_atoms::ATOM_2;
use literal_atoms::ATOM_3;
use literal_atoms::ATOM_4;
use literal_atoms::ATOM_5;
use literal_atoms::ATOM_6;
use literal_atoms::ATOM_7;
use literal_atoms::ATOM_8;
use literal_atoms::ATOM_9;
use literal_atoms::ATOM_10;
use literal_atoms::ATOM_11;
use literal_atoms::ATOM_12;
use literal_atoms::ATOM_13;
use literal_atoms::ATOM_14;
use literal_atoms::ATOM_15;
use literal_atoms::ATOM_16;
use literal_atoms::ATOM_17;
use literal_atoms::ATOM_18;
use literal_atoms::ATOM_19;
use literal_atoms::ATOM_20;
use literal_atoms::ATOM_21;
use literal_atoms::ATOM_22;
use literal_atoms::ATOM_23;
use literal_atoms::ATOM_24;
use literal_atoms::ATOM_25;
use literal_atoms::ATOM_26;
use literal_atoms::ATOM_27;
use literal_atoms::ATOM_28;
use literal_atoms::ATOM_29;
use literal_atoms::ATOM_30;
use literal_atoms::ATOM_31;
use literal_atoms::ATOM_32;
use literal_atoms::ATOM_33;
#[cfg(test)]
use literal_atoms::IMAGE_0;

#[cfg(all(test, target_os = "windows"))]
pub(crate) fn test_image_atom() -> *const StaticAtom {
    std::ptr::addr_of!(ATOM_0)
}

#[cfg(test)]
pub(crate) fn test_image_string() -> *const StringHeader {
    &IMAGE_0.string
}

runtime_layout!(
    READABLE_STATE, untyped,
    0x52540001,
    0,
    &raw const READABLE_STATE_PROTO_FAMILY,
    // node 26.12 ReadableState (26102c22f2, 247c0274c1): `fastChunk`,
    // `pipeOnData` and `pipePause` sit between `length` and `pipes`.
    [
        ATOM_0: (prim(num)), ATOM_1: (fresh(Array.prototype)), ATOM_2: (prim(num)),
        ATOM_3: (prim(num)), ATOM_31, ATOM_32, ATOM_33, ATOM_4, ATOM_5,
    ],
    realm = [
        "node:stream.Readable",
        "node:stream.Duplex",
        "node:stream.Transform",
        "node:stream.PassThrough"
    ]
);

runtime_layout!(
    WRITABLE_STATE, untyped,
    0x52540002,
    0,
    &raw const WRITABLE_STATE_PROTO_FAMILY,
    [
        ATOM_0: (prim(num)), ATOM_3: (prim(num)), ATOM_6: (prim(num)), ATOM_7,
        ATOM_8: (prim(num)), ATOM_9: (prim(num)), ATOM_10: (prim(num)),
    ],
    realm = [
        "node:stream.Writable",
        "node:stream.Duplex",
        "node:stream.Transform",
        "node:stream.PassThrough"
    ]
);

runtime_layout!(URL_SEARCH_PARAMS, untyped, 0x52540003, 0, &raw const URL_SEARCH_PARAMS_PROTO_FAMILY, [ATOM_11 => 66, ATOM_12 => 66], realm = ["URLSearchParams"]);

runtime_layout!(URL_COMPONENTS, untyped, 0x52540004, 0, &raw const URL_PROTO_FAMILY, [ATOM_13 => 66, ATOM_14 => 66, ATOM_15 => 66, ATOM_16 => 66, ATOM_17 => 66, ATOM_18 => 66, ATOM_19 => 66, ATOM_20 => 66, ATOM_21 => 66, ATOM_22 => 66, ATOM_23 => 66, ATOM_24 => 66], realm = ["URL"]);

runtime_layout!(
    ITERATOR_RESULT,
    untyped,
    0x52540005,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [ATOM_25, ATOM_26],
    realm = [
        "%ArrayIteratorPrototype%.next",
        "%StringIteratorPrototype%.next",
        "%MapIteratorPrototype%.next",
        "%SetIteratorPrototype%.next",
        "%GeneratorPrototype%.next",
        "%AsyncGeneratorPrototype%.next"
    ]
);

runtime_layout!(
    ITERATOR_RESULT_DONE_FIRST,
    untyped,
    0x52540006,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [ATOM_26, ATOM_25],
    // `fetch`: its response body stream resolves a pending `read()` from the
    // body bridge (turnloop_bridge::response_chunk), with no ReadableStream
    // constructor in the program.
    // URLSearchParams: its iterator ends with a done-first result.
    realm = [
        "ReadableStream",
        "fetch",
        "node:sqlite",
        "node:sqlite.default",
        "node:better-sqlite3",
        "URLSearchParams"
    ]
);

runtime_layout!(
    TIMEOUT,
    0x52540007,
    0,
    &raw const TIMEOUT_PROTO_FAMILY,
    [],
    realm = [
        "setTimeout",
        "setInterval",
        "node:timers.setTimeout",
        "node:timers.setInterval"
    ]
);

runtime_layout!(
    IMMEDIATE,
    0x52540008,
    0,
    &raw const IMMEDIATE_PROTO_FAMILY,
    [],
    realm = ["setImmediate", "node:timers.setImmediate"]
);

pub(crate) const URL_CLASS_ID: u32 = 0xFFFF0063;

#[cfg(any(test, target_family = "wasm"))]
pub(crate) mod atom_list;
mod global_atoms;
#[cfg(test)]
pub(crate) use global_atoms::builtin_global_layout_position;
pub(crate) use global_atoms::{GLOBAL_OBJECT, builtin_global_atom, builtin_global_slot};
mod stream_prototypes;
pub(crate) use stream_prototypes::*;
mod stream_instances;
pub(crate) use stream_instances::*;
mod http_instances;
pub(crate) use http_instances::*;

/// `Symbol.iterator` as a layout key (§6a, a well-known symbol atom).
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[unsafe(export_name = "perry_atom_well_known_iterator")]
static ATOM_SYMBOL_ITERATOR: StaticAtom = StaticAtom {
    hash: crate::codegen_abi::well_known_symbol_atom_hash(
        crate::codegen_abi::WELL_KNOWN_SYMBOL_ITERATOR,
    ),
    string: std::ptr::null(),
    kind: crate::codegen_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
    _pad: [0; 3],
    index: crate::codegen_abi::WELL_KNOWN_SYMBOL_ITERATOR,
};
// A `RegExp.prototype.exec` result array's named layout (`ArrayHeader.named`):
// `index`, `input`, `groups`.
runtime_layout!(
    REGEX_EXEC_NAMED,
    untyped,
    0x52540009,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [ATOM_SYMBOL_ITERATOR, ATOM_27, ATOM_28, ATOM_29],
    realm = ["RegExp"]
);
// A `d`-flag exec result's named layout: `index`, `input`, `groups`, `indices`.
runtime_layout!(
    REGEX_EXEC_INDICES_NAMED,
    untyped,
    0x5254000A,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [ATOM_SYMBOL_ITERATOR, ATOM_27, ATOM_28, ATOM_29, ATOM_30],
    realm = ["RegExp"]
);
// A `d`-flag `indices` array's named layout: `groups`.
runtime_layout!(
    REGEX_INDICES_GROUPS_NAMED,
    untyped,
    0x5254000B,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [ATOM_SYMBOL_ITERATOR, ATOM_29],
    realm = ["RegExp"]
);
// Empty array named family; absent iterator slot 0 is the hole marker.
runtime_layout!(
    ARRAY_NAMED,
    untyped,
    0x5254000D,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [ATOM_SYMBOL_ITERATOR],
    realm = ["Array"]
);

runtime_atom!(reuse ARGS_ATOM_LENGTH, "length", "6c656e677468");
runtime_atom!(ARGS_ATOM_CALLEE, "callee", "63616c6c6565");
// An arguments object (DESIGN_A5 §1): slot 0 `length`, 1 `callee`, 2
// @@iterator (%Array.prototype.values%), each W,¬E,C; the elements follow
// inline at slot 3 and are not keys (E from the GcHeader size word).
runtime_layout!(
    ARGUMENTS, untyped,
    kind = 13,
    0x5254_0020,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [ARGS_ATOM_LENGTH => 2, ARGS_ATOM_CALLEE => 2, ATOM_SYMBOL_ITERATOR => 2],
    realm = ["%ArgumentsBirth%"]
);
// A strict (or non-simple-parameter) arguments object: `callee` is the
// %ThrowTypeError% accessor pair, ¬E,¬C (key_attrs RESTRICTED entry = 63).
runtime_layout!(
    ARGUMENTS_STRICT, untyped,
    kind = 14,
    0x5254_0020,
    1,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [ARGS_ATOM_LENGTH => 2, ARGS_ATOM_CALLEE => 63, ATOM_SYMBOL_ITERATOR => 2],
    realm = ["%ArgumentsBirth%"]
);

// Fixed legacy SQLite column metadata; the five data properties are all present.
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[unsafe(export_name = "perry_image_literal_0_636f6c756d6e")]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__TEXT,__perry_strings")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perrystr$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_strings")
)]
static SQLITE_IMAGE_0: ImageString<7> = image(*b"column\0");
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[unsafe(export_name = "perry_atom_636f6c756d6e")]
static SQLITE_ATOM_0: StaticAtom = StaticAtom {
    hash: atom_hash(b"column"),
    string: std::ptr::addr_of!(SQLITE_IMAGE_0.string),
    kind: crate::codegen_abi::ATOM_KIND_STRING,
    _pad: [0; 3],
    index: 0,
};
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[unsafe(export_name = "perry_image_literal_0_6461746162617365")]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__TEXT,__perry_strings")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perrystr$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_strings")
)]
static SQLITE_IMAGE_1: ImageString<9> = image(*b"database\0");
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[unsafe(export_name = "perry_atom_6461746162617365")]
static SQLITE_ATOM_1: StaticAtom = StaticAtom {
    hash: atom_hash(b"database"),
    string: std::ptr::addr_of!(SQLITE_IMAGE_1.string),
    kind: crate::codegen_abi::ATOM_KIND_STRING,
    _pad: [0; 3],
    index: 0,
};
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[unsafe(export_name = "perry_image_literal_0_6e616d65")]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__TEXT,__perry_strings")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perrystr$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_strings")
)]
static SQLITE_IMAGE_2: ImageString<5> = image(*b"name\0");
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[unsafe(export_name = "perry_atom_6e616d65")]
static SQLITE_ATOM_2: StaticAtom = StaticAtom {
    hash: atom_hash(b"name"),
    string: std::ptr::addr_of!(SQLITE_IMAGE_2.string),
    kind: crate::codegen_abi::ATOM_KIND_STRING,
    _pad: [0; 3],
    index: 0,
};
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[unsafe(export_name = "perry_image_literal_0_7461626c65")]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__TEXT,__perry_strings")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perrystr$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_strings")
)]
static SQLITE_IMAGE_3: ImageString<6> = image(*b"table\0");
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[unsafe(export_name = "perry_atom_7461626c65")]
static SQLITE_ATOM_3: StaticAtom = StaticAtom {
    hash: atom_hash(b"table"),
    string: std::ptr::addr_of!(SQLITE_IMAGE_3.string),
    kind: crate::codegen_abi::ATOM_KIND_STRING,
    _pad: [0; 3],
    index: 0,
};
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[unsafe(export_name = "perry_image_literal_0_74797065")]
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__TEXT,__perry_strings")
)]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perrystr$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_strings")
)]
static SQLITE_IMAGE_4: ImageString<5> = image(*b"type\0");
#[cfg_attr(not(target_family = "wasm"), used(linker))]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".perryatm$m"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows", target_family = "wasm")),
    unsafe(link_section = "perry_atoms")
)]
#[unsafe(export_name = "perry_atom_74797065")]
static SQLITE_ATOM_4: StaticAtom = StaticAtom {
    hash: atom_hash(b"type"),
    string: std::ptr::addr_of!(SQLITE_IMAGE_4.string),
    kind: crate::codegen_abi::ATOM_KIND_STRING,
    _pad: [0; 3],
    index: 0,
};
runtime_layout!(
    SQLITE_COLUMN_METADATA,
    untyped,
    0x53514c01,
    0,
    crate::object::layout_desc::LAYOUT_PROTO_OBJECT,
    [
        SQLITE_ATOM_0,
        SQLITE_ATOM_1,
        SQLITE_ATOM_2,
        SQLITE_ATOM_3,
        SQLITE_ATOM_4
    ],
    realm = ["node:better-sqlite3"]
);

#[cfg(test)]
#[path = "runtime_layouts/slot_order_tests.rs"]
mod slot_order_tests;

#[cfg(test)]
#[path = "runtime_layouts/hole_tests.rs"]
pub(crate) mod hole_tests;

const fn runtime_layout_word(name: &str) -> u32 {
    const fn same(a: &str, b: &str) -> bool {
        let a = a.as_bytes();
        let b = b.as_bytes();
        if a.len() != b.len() {
            return false;
        }
        let mut i = 0;
        while i < a.len() {
            if a[i] != b[i] {
                return false;
            }
            i += 1;
        }
        true
    }
    // Word kind = prototype-identity kind: plain (%Object.prototype%), as
    // ITERATOR_RESULT; the object kind 13/14 is the ShapeRecord kind above.
    if same(name, "ARGUMENTS") {
        return crate::codegen_abi::native_layout_word("ARGUMENTS", 0);
    }
    if same(name, "ARGUMENTS_STRICT") {
        return crate::codegen_abi::native_layout_word("ARGUMENTS_STRICT", 0);
    }
    if same(name, "ARRAY_NAMED") {
        return crate::codegen_abi::native_layout_word("ARRAY_NAMED", 0);
    }
    if same(name, "ARRAY_PROTOTYPE_NAMED") {
        return crate::codegen_abi::native_layout_word("ARRAY_PROTOTYPE_NAMED", 0);
    }
    if same(name, "DGRAM_RINFO") {
        return crate::codegen_abi::native_layout_word("DGRAM_RINFO", 0);
    }
    if same(name, "DUPLEX") {
        return crate::codegen_abi::native_layout_word("DUPLEX", 1);
    }
    if same(name, "DUPLEX_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("DUPLEX_PROTOTYPE", 1);
    }
    if same(name, "EE_ASYNC_RESOURCE_PROTO") {
        return crate::codegen_abi::native_layout_word("EE_ASYNC_RESOURCE_PROTO", 0);
    }
    if same(name, "EVENT_EMITTER") {
        return crate::codegen_abi::native_layout_word("EVENT_EMITTER", 1);
    }
    if same(name, "EVENT_EMITTER_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("EVENT_EMITTER_PROTOTYPE", 0);
    }
    if same(name, "FUNCTION_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("FUNCTION_PROTOTYPE", 0);
    }
    if same(name, "MAP_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("MAP_PROTOTYPE", 0);
    }
    if same(name, "TYPED_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("TYPED_ARRAY_PROTOTYPE", 0);
    }
    if same(name, "INT8_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("INT8_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "UINT8_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("UINT8_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "UINT8_CLAMPED_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("UINT8_CLAMPED_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "INT16_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("INT16_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "UINT16_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("UINT16_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "INT32_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("INT32_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "UINT32_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("UINT32_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "FLOAT16_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("FLOAT16_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "FLOAT32_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("FLOAT32_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "FLOAT64_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("FLOAT64_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "BIGINT64_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("BIGINT64_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "BIGUINT64_ARRAY_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("BIGUINT64_ARRAY_PROTOTYPE", 1);
    }
    if same(name, "SET_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("SET_PROTOTYPE", 0);
    }
    if same(name, "REGEXP_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("REGEXP_PROTOTYPE", 0);
    }
    if same(name, "TEXT_DECODER_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("TEXT_DECODER_PROTOTYPE", 0);
    }
    if same(name, "EVENT_TARGET_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("EVENT_TARGET_PROTOTYPE", 0);
    }
    if same(name, "ERROR_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("ERROR_PROTOTYPE", 0);
    }
    if same(name, "HTTP_SERVER") {
        return crate::codegen_abi::native_layout_word("HTTP_SERVER", 1);
    }
    if same(name, "IMMEDIATE") {
        return crate::codegen_abi::native_layout_word("IMMEDIATE", 1);
    }
    if same(name, "INCOMING_MESSAGE") {
        return crate::codegen_abi::native_layout_word("INCOMING_MESSAGE", 1);
    }
    if same(name, "INCOMING_MESSAGE_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("INCOMING_MESSAGE_PROTOTYPE", 1);
    }
    if same(name, "ITERATOR_RESULT") {
        return crate::codegen_abi::native_layout_word("ITERATOR_RESULT", 0);
    }
    if same(name, "ITERATOR_RESULT_DONE_FIRST") {
        return crate::codegen_abi::native_layout_word("ITERATOR_RESULT_DONE_FIRST", 0);
    }
    if same(name, "LEGACY_STREAM") {
        return crate::codegen_abi::native_layout_word("LEGACY_STREAM", 1);
    }
    if same(name, "NATIVE_CTOR_DUPLEX") {
        return crate::codegen_abi::native_layout_word("NATIVE_CTOR_DUPLEX", 2);
    }
    if same(name, "NATIVE_CTOR_EVENT_EMITTER") {
        return crate::codegen_abi::native_layout_word("NATIVE_CTOR_EVENT_EMITTER", 2);
    }
    if same(name, "NATIVE_CTOR_INCOMING_MESSAGE") {
        return crate::codegen_abi::native_layout_word("NATIVE_CTOR_INCOMING_MESSAGE", 2);
    }
    if same(name, "NATIVE_CTOR_OUTGOING_MESSAGE") {
        return crate::codegen_abi::native_layout_word("NATIVE_CTOR_OUTGOING_MESSAGE", 2);
    }
    if same(name, "NATIVE_CTOR_PASSTHROUGH") {
        return crate::codegen_abi::native_layout_word("NATIVE_CTOR_PASSTHROUGH", 2);
    }
    if same(name, "NATIVE_CTOR_READABLE") {
        return crate::codegen_abi::native_layout_word("NATIVE_CTOR_READABLE", 2);
    }
    if same(name, "NATIVE_CTOR_SERVER_RESPONSE") {
        return crate::codegen_abi::native_layout_word("NATIVE_CTOR_SERVER_RESPONSE", 2);
    }
    if same(name, "NATIVE_CTOR_STREAM") {
        return crate::codegen_abi::native_layout_word("NATIVE_CTOR_STREAM", 2);
    }
    if same(name, "NATIVE_CTOR_TRANSFORM") {
        return crate::codegen_abi::native_layout_word("NATIVE_CTOR_TRANSFORM", 2);
    }
    if same(name, "NATIVE_CTOR_WRITABLE") {
        return crate::codegen_abi::native_layout_word("NATIVE_CTOR_WRITABLE", 2);
    }
    if same(name, "GLOBAL_OBJECT") {
        return crate::codegen_abi::native_layout_word("GLOBAL_OBJECT", 0);
    }
    if same(name, "OBJECT_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("OBJECT_PROTOTYPE", 2);
    }
    if same(name, "OUTGOING_MESSAGE_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("OUTGOING_MESSAGE_PROTOTYPE", 1);
    }
    if same(name, "PARSE_ARGS_RESULT") {
        return crate::codegen_abi::native_layout_word("PARSE_ARGS_RESULT", 0);
    }
    if same(name, "PASSTHROUGH") {
        return crate::codegen_abi::native_layout_word("PASSTHROUGH", 1);
    }
    if same(name, "PASSTHROUGH_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("PASSTHROUGH_PROTOTYPE", 1);
    }
    if same(name, "READABLE") {
        return crate::codegen_abi::native_layout_word("READABLE", 1);
    }
    if same(name, "READABLE_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("READABLE_PROTOTYPE", 1);
    }
    if same(name, "READABLE_STATE") {
        return crate::codegen_abi::native_layout_word("READABLE_STATE", 1);
    }
    if same(name, "READABLE_STATE_PROTO") {
        return crate::codegen_abi::native_layout_word("READABLE_STATE_PROTO", 0);
    }
    if same(name, "RECORD_F0_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F0_0", 0);
    }
    if same(name, "RECORD_F13_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F13_0", 0);
    }
    if same(name, "RECORD_F17_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F17_0", 0);
    }
    if same(name, "RECORD_F20_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F20_0", 0);
    }
    if same(name, "RECORD_F29_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F29_0", 0);
    }
    if same(name, "RECORD_F30_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F30_0", 0);
    }
    if same(name, "RECORD_F31_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F31_0", 0);
    }
    if same(name, "RECORD_F327_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F327_0", 0);
    }
    if same(name, "RECORD_F328_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F328_0", 0);
    }
    if same(name, "RECORD_F37_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F37_0", 0);
    }
    if same(name, "RECORD_F411_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F411_0", 0);
    }
    if same(name, "RECORD_F412_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F412_0", 0);
    }
    if same(name, "RECORD_F413_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F413_0", 0);
    }
    if same(name, "RECORD_F414_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F414_0", 0);
    }
    if same(name, "RECORD_F418_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F418_0", 0);
    }
    if same(name, "RECORD_F426_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F426_0", 0);
    }
    if same(name, "RECORD_F427_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F427_0", 0);
    }
    if same(name, "RECORD_F429_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F429_0", 0);
    }
    if same(name, "RECORD_F430_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F430_0", 0);
    }
    if same(name, "RECORD_F434_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F434_0", 0);
    }
    if same(name, "RECORD_F470_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F470_0", 0);
    }
    if same(name, "RECORD_F471_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F471_0", 0);
    }
    if same(name, "RECORD_F473_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F473_0", 0);
    }
    if same(name, "RECORD_F483_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F483_0", 0);
    }
    if same(name, "RECORD_F487_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F487_0", 0);
    }
    if same(name, "RECORD_F568_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F568_0", 0);
    }
    if same(name, "RECORD_F6_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F6_0", 0);
    }
    if same(name, "RECORD_F7_0") {
        return crate::codegen_abi::native_layout_word("RECORD_F7_0", 0);
    }
    if same(name, "RECORD_PCHECKED031") {
        return crate::codegen_abi::native_layout_word("RECORD_PCHECKED031", 0);
    }
    if same(name, "RECORD_Q435_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q435_0", 0);
    }
    if same(name, "RECORD_Q436_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q436_0", 0);
    }
    if same(name, "RECORD_Q439_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q439_0", 0);
    }
    if same(name, "RECORD_Q440_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q440_0", 0);
    }
    if same(name, "RECORD_Q441_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q441_0", 0);
    }
    if same(name, "RECORD_Q443_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q443_0", 0);
    }
    if same(name, "RECORD_Q448_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q448_0", 0);
    }
    if same(name, "RECORD_Q449_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q449_0", 0);
    }
    if same(name, "RECORD_Q450_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q450_0", 0);
    }
    if same(name, "RECORD_Q451_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q451_0", 0);
    }
    if same(name, "RECORD_Q452_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q452_0", 0);
    }
    if same(name, "RECORD_Q453_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q453_0", 0);
    }
    if same(name, "RECORD_Q454_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q454_0", 0);
    }
    if same(name, "RECORD_Q455_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q455_0", 0);
    }
    if same(name, "RECORD_Q456_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q456_0", 0);
    }
    if same(name, "RECORD_Q457_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q457_0", 0);
    }
    if same(name, "RECORD_Q458_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q458_0", 0);
    }
    if same(name, "RECORD_Q459_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q459_0", 0);
    }
    if same(name, "RECORD_Q460_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q460_0", 0);
    }
    if same(name, "RECORD_Q461_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q461_0", 0);
    }
    if same(name, "RECORD_Q462_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q462_0", 0);
    }
    if same(name, "RECORD_Q463_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q463_0", 0);
    }
    if same(name, "RECORD_Q464_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q464_0", 0);
    }
    if same(name, "RECORD_Q465_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q465_0", 0);
    }
    if same(name, "RECORD_Q466_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q466_0", 0);
    }
    if same(name, "RECORD_Q467_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q467_0", 0);
    }
    if same(name, "RECORD_Q468_0") {
        return crate::codegen_abi::native_layout_word("RECORD_Q468_0", 0);
    }
    if same(name, "RECORD_Q468_1") {
        return crate::codegen_abi::native_layout_word("RECORD_Q468_1", 0);
    }
    if same(name, "RECORD_Q468_2") {
        return crate::codegen_abi::native_layout_word("RECORD_Q468_2", 0);
    }
    if same(name, "RECORD_Q468_3") {
        return crate::codegen_abi::native_layout_word("RECORD_Q468_3", 0);
    }
    if same(name, "RECORD_U610") {
        return crate::codegen_abi::native_layout_word("RECORD_U610", 0);
    }
    if same(name, "RECORD_U613") {
        return crate::codegen_abi::native_layout_word("RECORD_U613", 0);
    }
    if same(name, "RECORD_V026") {
        return crate::codegen_abi::native_layout_word("RECORD_V026", 0);
    }
    if same(name, "REGEX_EXEC_INDICES_NAMED") {
        return crate::codegen_abi::native_layout_word("REGEX_EXEC_INDICES_NAMED", 0);
    }
    if same(name, "REGEX_EXEC_NAMED") {
        return crate::codegen_abi::native_layout_word("REGEX_EXEC_NAMED", 0);
    }
    if same(name, "REGEX_INDICES_GROUPS_NAMED") {
        return crate::codegen_abi::native_layout_word("REGEX_INDICES_GROUPS_NAMED", 0);
    }
    if same(name, "SERVER_RESPONSE") {
        return crate::codegen_abi::native_layout_word("SERVER_RESPONSE", 1);
    }
    if same(name, "SERVER_RESPONSE_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("SERVER_RESPONSE_PROTOTYPE", 1);
    }
    if same(name, "SPAWN_SYNC_RESULT") {
        return crate::codegen_abi::native_layout_word("SPAWN_SYNC_RESULT", 0);
    }
    if same(name, "SQLITE_COLUMN_METADATA") {
        return crate::codegen_abi::native_layout_word("SQLITE_COLUMN_METADATA", 0);
    }
    if same(name, "STREAM_EVENTS_DUPLEX") {
        return crate::codegen_abi::native_layout_word("STREAM_EVENTS_DUPLEX", 0);
    }
    if same(name, "STREAM_EVENTS_OUTGOING") {
        return crate::codegen_abi::native_layout_word("STREAM_EVENTS_OUTGOING", 0);
    }
    if same(name, "STREAM_EVENTS_READABLE") {
        return crate::codegen_abi::native_layout_word("STREAM_EVENTS_READABLE", 0);
    }
    if same(name, "STREAM_EVENTS_WRITABLE") {
        return crate::codegen_abi::native_layout_word("STREAM_EVENTS_WRITABLE", 0);
    }
    if same(name, "STREAM_ONCE_WRAPPER") {
        return crate::codegen_abi::native_layout_word("STREAM_ONCE_WRAPPER", 2);
    }
    if same(name, "STREAM_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("STREAM_PROTOTYPE", 1);
    }
    if same(name, "TIMEOUT") {
        return crate::codegen_abi::native_layout_word("TIMEOUT", 1);
    }
    if same(name, "TRANSFORM") {
        return crate::codegen_abi::native_layout_word("TRANSFORM", 1);
    }
    if same(name, "TRANSFORM_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("TRANSFORM_PROTOTYPE", 1);
    }
    if same(name, "URL_COMPONENTS") {
        return crate::codegen_abi::native_layout_word("URL_COMPONENTS", 1);
    }
    if same(name, "URL_SEARCH_PARAMS") {
        return crate::codegen_abi::native_layout_word("URL_SEARCH_PARAMS", 1);
    }
    if same(name, "WRITABLE") {
        return crate::codegen_abi::native_layout_word("WRITABLE", 1);
    }
    if same(name, "WRITABLE_PROTOTYPE") {
        return crate::codegen_abi::native_layout_word("WRITABLE_PROTOTYPE", 1);
    }
    if same(name, "WRITABLE_STATE") {
        return crate::codegen_abi::native_layout_word("WRITABLE_STATE", 1);
    }
    if same(name, "WRITABLE_STATE_PROTO") {
        return crate::codegen_abi::native_layout_word("WRITABLE_STATE_PROTO", 0);
    }
    #[cfg(test)]
    if same(name, "HOLEY") {
        return test_layout_word(0);
    }
    #[cfg(test)]
    if same(name, "HOLEY_PERMUTED") {
        return test_layout_word(1);
    }
    #[cfg(test)]
    if same(name, "SOLID") {
        return test_layout_word(2);
    }
    #[cfg(test)]
    if same(name, "PERMUTED") {
        return test_layout_word(3);
    }
    #[cfg(test)]
    if same(name, "POSITIONAL") {
        return test_layout_word(4);
    }
    #[cfg(test)]
    if same(name, "SYMBOL_PERMUTED") {
        return test_layout_word(5);
    }
    #[cfg(test)]
    if same(name, "PREFIX_MOVED") {
        return test_layout_word(6);
    }
    #[cfg(test)]
    if same(name, "LITERAL_OPTIONAL") {
        return test_layout_word(7);
    }
    #[cfg(test)]
    if same(name, "ARRAY_LATE") {
        return test_layout_word(8);
    }
    #[cfg(test)]
    if same(name, "DEFINED_HOLE") {
        return test_layout_word(9);
    }
    panic!("runtime descriptor absent from native catalog");
}

/// The rows of the runtime layouts only perry-runtime's own tests declare
/// (`HOLEY` … `DEFINED_HOLE` above): the band right after the native
/// rows. They are runtime layouts like the native ones, so their shape is
/// installed at their first birth; no startup walk sees them.
#[cfg(test)]
const TEST_LAYOUT_ROWS: u32 = 13;
#[cfg(not(test))]
const TEST_LAYOUT_ROWS: u32 = 0;

/// The word of test-band row `k`; `k >= TEST_LAYOUT_ROWS` names a row past
/// the band (the family rows a literal test descriptor takes). Rows 0..10 are
/// the `runtime_layout!` test layouts above, 10..13 the hand-written test
/// descriptors (`decl_prototype_birth_tests`, `class_family_birth`,
/// `hole_tests`). Counted from the native rows, so a native row added on
/// either side of a merge moves the band instead of landing a test layout on
/// a native row (the empty ordinary row is the last native one). The word
/// carries the physical row minus [`LAYOUT_ROW_BIAS`] like every row word.
///
/// [`LAYOUT_ROW_BIAS`]: crate::codegen_abi::LAYOUT_ROW_BIAS
#[cfg(test)]
pub(crate) const fn test_layout_word(k: u32) -> u32 {
    use crate::codegen_abi::{LAYOUT_ROW_BIAS, LAYOUT_ROW_MASK, LAYOUT_TAG, NATIVE_LAYOUT_ROWS};
    LAYOUT_TAG | ((NATIVE_LAYOUT_ROWS + k).wrapping_sub(LAYOUT_ROW_BIAS) & LAYOUT_ROW_MASK)
}

/// Rows below this bound are runtime layouts (`runtime_layout!`): the
/// ABI's native rows, and in perry-runtime's tests the test band.
pub(crate) const RUNTIME_LAYOUT_ROWS: u32 =
    crate::codegen_abi::NATIVE_LAYOUT_ROWS + TEST_LAYOUT_ROWS;

#[cfg(test)]
#[path = "runtime_layouts/source_equivalence_tests.rs"]
mod source_equivalence_tests;

#[cfg(test)]
mod realm_manifest_layout_facts {
    include!(concat!(env!("OUT_DIR"), "/realm_layout_facts_test.rs"));
}
