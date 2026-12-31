//! Typed runtime layout slots (rule LAYOUT-BIRTH, D1). A `runtime_layout!`
//! key may declare its value type, `ATOM: (operand) @ slot`, in the realm
//! operand grammar the compiler reads (`realm_layouts`). The declaration
//! also makes the key a [`LayoutKey`] whose [`LayoutKey::Value`] is the Rust
//! form of that type ([`slot_ty!`]), and the runtime's writers of the slot
//! take that type when the runtime selects the layout slot. A native property
//! operation on a program-selected destination joins the ordinary property
//! stores on that object, including when the key resolves to a physical slot.
use crate::value::{TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED};

/// A typed key of a runtime layout: its slot and the values stored in it.
pub trait LayoutKey: super::runtime_layouts::key_seal::Sealed {
    const SLOT: u32;
    type Value: SlotValue;
}

/// Initialize a key on a live object born on its declaring layout.
pub(crate) unsafe fn init_key<K: LayoutKey>(object: *mut super::ObjectHeader, value: K::Value) {
    super::js_object_set_field(
        object,
        K::SLOT,
        crate::JSValue::from_bits(value.bits().to_bits()),
    );
}

/// [`init_key`] of a value the collector never moves nor frees (a Number, a
/// static atom), on an object born since the last collection point.
///
/// # Safety
/// `object` is that fresh object, on the layout that declares `K`.
pub(crate) unsafe fn init_leaf_key<K: LayoutKey>(
    object: *mut super::ObjectHeader,
    value: K::Value,
) {
    // GC_STORE_AUDIT(INIT): a fresh object's slot takes a word that names no collectable cell.
    crate::meta_slots_of!(crate::meta_obj_runtime_born!(object))
        .cast::<u64>()
        .add(K::SLOT as usize)
        .write(value.bits().to_bits());
}

/// A value of a declared slot type, as the NaN-boxed word stored.
pub trait SlotValue {
    fn bits(self) -> f64;
}

/// Temporary writer for a key left untyped by its declaring layout.
pub struct Untyped(pub(crate) f64);
impl SlotValue for Untyped {
    fn bits(self) -> f64 {
        self.0
    }
}

/// `prim(num)`.
pub struct Num(pub f64);
/// `prim(str)`: a string value.
pub struct Str(f64);
/// `prim(bool)`.
pub struct Bool(pub bool);
/// `prim(null)`.
pub struct Null;
/// `prim(undefined)`.
pub struct Undef;
/// `never`: no layout-selected writer fills this optional key. Ordinary
/// property operations on a program-selected destination may create it.
pub enum Never {}
/// `arg(N)`: the value the birth received as its argument `N`.
pub struct Arg<const N: usize>(f64);
/// The named property of a constructor argument.
pub struct ArgumentProperty<const N: usize, K>(f64, std::marker::PhantomData<K>);
pub trait ArgumentKey {
    const NAME: &'static [u8];
}

impl<const N: usize, K: ArgumentKey> ArgumentProperty<N, K> {
    pub(crate) fn read(scope: &crate::gc::RuntimeHandleScope, arg: f64) -> Self {
        let target = scope.root_nanbox_f64(arg);
        let key = crate::string::intern_ascii_literal(K::NAME);
        let key = crate::value::nanbox_string_key(key);
        let target = target.get_nanbox_f64();
        Self(
            crate::proxy::js_reflect_get(target, key, target),
            std::marker::PhantomData,
        )
    }
    /// The property as its caller read it.
    pub(crate) fn already_read(value: f64) -> Self {
        Self(value, std::marker::PhantomData)
    }
}
impl<const N: usize, K> SlotValue for ArgumentProperty<N, K> {
    fn bits(self) -> f64 {
        self.0
    }
}

/// A Get of a runtime symbol on a constructor's live prototype. The atom
/// is selected by the layout operand. Only the read can create its witness.
pub struct PrototypeSymbol<const INDEX: u32>(f64);

impl<const INDEX: u32> PrototypeSymbol<INDEX> {
    pub(crate) fn read(prototype: f64) -> Self {
        let scope = crate::gc::RuntimeHandleScope::new();
        let prototype = scope.root_nanbox_f64(prototype);
        let key = super::runtime_layouts::symbol_value_at::<INDEX>();
        // An own data value of an ordinary object is what the Get answers.
        let own =
            super::field_get_set::runtime_read_site::object_receiver(prototype.get_nanbox_f64())
                .and_then(|object| {
                    let symbol = (key.to_bits() & crate::value::POINTER_MASK) as usize;
                    // SAFETY: a live ordinary object, and nothing allocates.
                    unsafe { super::shaped_symbols::own_data_value(object, symbol) }
                });
        if let Some(value) = own {
            return Self(f64::from_bits(value));
        }
        Self(
            crate::object::native_module::constructor_shapes::capture_property_get(
                prototype.get_nanbox_f64(),
                key,
            ),
        )
    }
}

impl<const INDEX: u32> SlotValue for PrototypeSymbol<INDEX> {
    fn bits(self) -> f64 {
        self.0
    }
}

/// `fresh(..)` / `born(..)`: an object the runtime made for the slot;
/// `native(..)`: the named runtime intrinsic.
pub struct Obj(f64);
/// `a | b`.
pub enum Or<A, B> {
    A(A),
    B(B),
}

impl Str {
    /// A string the runtime allocated.
    pub fn new(s: *const crate::string::StringHeader) -> Self {
        Self(crate::value::nanbox_string_key(s))
    }
    /// A value the caller holds as a string.
    pub fn of(v: f64) -> Self {
        debug_assert!(crate::value::JSValue::from_bits(v.to_bits()).is_string());
        Self(v)
    }
}
impl<const N: usize> Arg<N> {
    /// The birth's argument `N`, as it received it.
    pub fn of(v: f64) -> Self {
        Self(v)
    }
}
impl Obj {
    /// An object the runtime allocated for the slot.
    pub fn of(v: f64) -> Self {
        debug_assert!(crate::value::JSValue::from_bits(v.to_bits()).is_pointer());
        Self(v)
    }
}

impl SlotValue for Num {
    fn bits(self) -> f64 {
        self.0
    }
}
impl SlotValue for Str {
    fn bits(self) -> f64 {
        self.0
    }
}
impl SlotValue for Bool {
    fn bits(self) -> f64 {
        f64::from_bits(if self.0 { TAG_TRUE } else { TAG_FALSE })
    }
}
impl SlotValue for Null {
    fn bits(self) -> f64 {
        f64::from_bits(TAG_NULL)
    }
}
impl SlotValue for Undef {
    fn bits(self) -> f64 {
        f64::from_bits(TAG_UNDEFINED)
    }
}
impl SlotValue for Never {
    fn bits(self) -> f64 {
        match self {}
    }
}
impl<const N: usize> SlotValue for Arg<N> {
    fn bits(self) -> f64 {
        self.0
    }
}
impl SlotValue for Obj {
    fn bits(self) -> f64 {
        self.0
    }
}
impl<A: SlotValue, B: SlotValue> SlotValue for Or<A, B> {
    fn bits(self) -> f64 {
        match self {
            Or::A(a) => a.bits(),
            Or::B(b) => b.bits(),
        }
    }
}

/// The Rust type of a declared slot type (the operand tokens of
/// `ATOM: (operand)`). A form without a Rust type does not compile.
macro_rules! slot_ty {
    (accessor(get = $get:literal, set = $set:literal)) => { $crate::object::accessor_pair::LayoutPair<true, true> };
    (accessor(set = $set:literal, get = $get:literal)) => { $crate::object::accessor_pair::LayoutPair<true, true> };
    (accessor(get = $get:literal)) => { $crate::object::accessor_pair::LayoutPair<true, false> };
    (accessor(set = $set:literal)) => { $crate::object::accessor_pair::LayoutPair<false, true> };
    (prim(num)) => { $crate::object::slot_value::Num };
    (prim(str)) => { $crate::object::slot_value::Str };
    (prim(bool)) => { $crate::object::slot_value::Bool };
    (prim(null)) => { $crate::object::slot_value::Null };
    (prim(undefined)) => { $crate::object::slot_value::Undef };
    (prim($a:ident | $($b:ident)|+)) => {
        $crate::object::slot_value::Or<$crate::object::slot_value::slot_ty!(prim($a)), $crate::object::slot_value::slot_ty!(prim($($b)|+))>
    };
    (never) => { $crate::object::slot_value::Never };
    (field(field(native($ctor:literal), prototype), symbol($atom:ident))) => {
        $crate::object::slot_value::PrototypeSymbol<{ $crate::object::runtime_layouts::$atom::INDEX }>
    };
    (arg($n:literal)) => { $crate::object::slot_value::Arg<$n> };
    (fresh($($t:tt)*)) => { $crate::object::slot_value::Obj };
    (born($($t:tt)*)) => { $crate::object::slot_value::Obj };
    (native($($t:tt)*)) => { $crate::object::slot_value::Obj };
    ($k:ident($($x:tt)*) | $($rest:tt)+) => {
        $crate::object::slot_value::Or<$crate::object::slot_value::slot_ty!($k($($x)*)), $crate::object::slot_value::slot_ty!($($rest)+)>
    };
}
pub(crate) use slot_ty;
