//! A class's ClassBody instance members as compiled: static image data.
//!
//! Codegen emits one constant [`ClassDeclaration`] per class into the image
//! (its method bodies, closure-convention entries, accessor halves, member
//! names and source order) and module init hands its address to
//! [`js_register_class_declaration`] once per class declaration. A native
//! class passes a Rust `static` the same way. Nothing here is written per
//! class evaluation: the image's index holds one link-time-constant address
//! per declared class id, so it is bounded by the program's class ids and
//! dies with the image.
//!
//! A computed member (`[k]() {}`) is a declaration whose name is unknown
//! until its class definition evaluates the key. Each evaluation names it on
//! the class holder (the class function object, `class_value_ptr`) as a
//! traced internal slot, overwriting the previous evaluation's name, so the
//! per-evaluation part lives on the holder and the declaration stays static.
//!
//! The decl prototype is born at most once per class per agent. Its members
//! are installed in definition order, and a birth that meets a computed
//! member whose name the definition has not evaluated yet stops there,
//! recording where on the holder; naming that member installs it and the
//! members after it up to the next unnamed one. ClassBody order holds even
//! though a computed registration must mint the holder (and so birth the
//! prototype) to have somewhere to keep the name.

use super::*;
use crate::codegen_abi::{LayoutWord, ShapeId};

/// [`ClassMemberDecl::kind`]: a method.
pub const CLASS_MEMBER_METHOD: u8 = 0;
/// [`ClassMemberDecl::kind`]: an accessor's getter half.
pub const CLASS_MEMBER_GETTER: u8 = 1;
/// [`ClassMemberDecl::kind`]: an accessor's setter half.
pub const CLASS_MEMBER_SETTER: u8 = 2;
/// [`ClassMemberDecl::flags`]: the method's last parameter is a synthesized
/// `arguments` object.
pub const CLASS_MEMBER_SYNTHETIC_ARGUMENTS: u8 = 1;
/// [`ClassMemberDecl::flags`]: the method has a trailing user rest parameter.
pub const CLASS_MEMBER_REST: u8 = 2;
/// [`ClassMemberDecl::flags`]: the name bytes are valid UTF-8, proven by the
/// emitter (see `perry_abi::layouts::CLASS_MEMBER_NAME_UTF8`).
pub const CLASS_MEMBER_NAME_UTF8: u8 = perry_abi::layouts::CLASS_MEMBER_NAME_UTF8;
/// [`ClassMemberDecl::flags`]: the member is keyed by the symbol the compiler
/// knows; `name` holds that symbol's `Symbol.for` spelling, never a string key.
pub const CLASS_MEMBER_NAME_SYMBOL: u8 = perry_abi::layouts::CLASS_MEMBER_NAME_SYMBOL;
/// [`ClassMemberDecl::flags`]: see `perry_abi::layouts::CLASS_MEMBER_AT_HOME`.
pub const CLASS_MEMBER_AT_HOME: u8 = perry_abi::layouts::CLASS_MEMBER_AT_HOME;

/// One instance ClassBody member. Layout shared with codegen
/// (`{ ptr, ptr, ptr, i32, i32, i32, i8, i8, i16 }`, 40 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ClassMemberDecl {
    /// UTF-8 name bytes, or null for a computed key.
    pub name: *const u8,
    /// Method body `fn(this, args..) -> f64`, getter `fn(this) -> f64` or
    /// setter `fn(this, value) -> f64`.
    pub code: *const u8,
    /// A method's closure-convention entry (`<method>__eclo`'s
    /// `JsFunctionInfo`), or null.
    pub entry: *const u8,
    pub name_len: u32,
    /// The member's source-order token (its HIR function id); a computed
    /// member's registration names it by this token.
    pub definition_order: u32,
    /// A method's total parameter count (dispatch arity).
    pub param_count: u32,
    pub kind: u8,
    pub flags: u8,
    /// A setter's spec `.length`; in a record ([`CLASS_DECL_RECORD`]) also a
    /// method's. -1 when none was recorded.
    pub set_length: i16,
}

/// [`ClassDeclaration::flags`]: some member is an accessor half.
pub const CLASS_DECL_HAS_ACCESSORS: u32 = 1;
/// [`ClassDeclaration::flags`]: some member is computed (named per class
/// definition).
pub const CLASS_DECL_HAS_COMPUTED: u32 = 2;
/// A default derived constructor forwards its original args before own fields.
pub const CLASS_DECL_DEFAULT_DERIVED: u32 = 4;
/// A compiler-generated closed object-literal layout, not a JS class identity.
pub const CLASS_DECL_ANONYMOUS: u32 = 8;
/// A declared/native class identity, independent of its current live members.
pub const CLASS_DECL_DECLARED: u32 = 16;
/// [`ClassDeclaration::flags`]: the emitter drew every literal member name of
/// this declaration from one per-module string pool, so two literal members
/// have equal names exactly when their `name` pointers are equal. Without it
/// (a native or hand-built declaration) names compare by bytes.
pub const CLASS_DECL_NAMES_POOLED: u32 = 32;
/// R-CLASS-RECORD-STATIC: the declaration is the class's static record, as
/// only codegen emits it. The class id is registered by the declaration
/// itself, [`ClassDeclaration::length`] is the class `.length`, each named
/// method member's `definition_order` is its string member order and its
/// `set_length` slot its spec `.length` (when that fits the slot). Module init
/// makes none of those registrations; the run-time tables hold only what the
/// program changes later, and their entries win over the record.
pub const CLASS_DECL_RECORD: u32 = 64;
/// [`ClassMemberDecl::flags`]: see
/// `perry_abi::layouts::CLASS_MEMBER_READS_CAPTURES`.
pub const CLASS_MEMBER_READS_CAPTURES: u8 = perry_abi::layouts::CLASS_MEMBER_READS_CAPTURES;
/// See `perry_abi::layouts::CLASS_DECL_INSTANCE_CAPTURES`.
pub const CLASS_DECL_INSTANCE_CAPTURES: u32 = perry_abi::layouts::CLASS_DECL_INSTANCE_CAPTURES;
const CLASS_DECL_ROLE_MASK: u32 = CLASS_DECL_ANONYMOUS | CLASS_DECL_DECLARED;

/// A class's instance members, in definition order, the compiler's candidate
/// shape for its prototype birth (0 for none) and summary flags. Layout
/// shared with codegen
/// (`{ ptr, i32, i32, i32, i32, ptr, ptr, ptr, ptr, ptr, i32, i32, ptr, i64, ptr }`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ClassDeclaration {
    pub members: *const ClassMemberDecl,
    pub member_count: u32,
    pub birth_shape: ShapeId,
    pub flags: u32,
    /// Immutable static-prefix word for birth_shape, or zero together with that identity.
    pub birth_layout_word: LayoutWord,
    /// The compiler-owned instance layout, independent of class evaluation.
    pub instance_layout: *const crate::object::layout_desc::PerryLayoutDesc,
    /// The family's creation split (`layout_desc::PerryFamilyVariants`), or
    /// null: the layouts of births by a constructor argument's constant.
    pub instance_variants: *const crate::object::layout_desc::PerryFamilyVariants,
    /// Own-field initializer `fn(this: f64) -> f64`, for a default derived ctor.
    pub default_derived_initializer: *const u8,
    /// R-CLASS-PROTO-IMAGE: the key records of the prototype's static
    /// content (`constructor`, the string members, then the known-symbol
    /// members, each with its attribute entry), one per slot of
    /// `prototype_image_keys`; null with it.
    pub prototype_keys: *const crate::object::layout_desc::PerryLayoutKey,
    /// The canonical key list of those records as an immutable image cell
    /// (its length is the record count), or null. The prototype's birth
    /// links it instead of growing a list key by key.
    pub prototype_image_keys: *mut crate::array::ArrayHeader,
    /// The class `.length` when [`CLASS_DECL_RECORD`] is set, else 0 and unread.
    pub length: u32,
    /// R-CLASS-KEY-CELL: the field count of the class keys global whose list
    /// is [`Self::instance_keys`] (0 with a null list).
    pub instance_field_count: u32,
    /// R-CLASS-KEY-CELL: the class's instance key list as the seed unit's
    /// immutable image cell, or null. Module init no longer builds the list
    /// (`js_build_class_keys_array`), so the class keys memo and the class's
    /// shape-cache slot have no init entry: their readers answer from here
    /// when no run-time build wrote one.
    pub instance_keys: *mut crate::array::ArrayHeader,
    /// R-CLASS-KEY-CELL: the birth rep that build gave the slot's shape.
    pub instance_rep: u64,
    /// R-CLASS-KEY-CELL: the seed image's node for [`Self::instance_keys`]
    /// (the node the agent's trie births it on), or null. A hint the list's
    /// consumers validate per use, as every holder's node.
    pub instance_node: *const u32,
}

// SAFETY: image constants (or leaked test copies): never written after
// registration, and the pointers they hold name immutable code and bytes.
const _: () = {
    let ptr = std::mem::size_of::<*const u8>();
    assert!(std::mem::size_of::<ClassMemberDecl>() == 3 * ptr + 16);
    assert!(std::mem::offset_of!(ClassMemberDecl, flags) == 3 * ptr + 13);
    assert!(CLASS_MEMBER_NAME_UTF8 & (CLASS_MEMBER_SYNTHETIC_ARGUMENTS | CLASS_MEMBER_REST) == 0);
};

unsafe impl Sync for ClassMemberDecl {}
unsafe impl Send for ClassMemberDecl {}
unsafe impl Sync for ClassDeclaration {}
unsafe impl Send for ClassDeclaration {}

impl ClassDeclaration {
    /// A native class's declaration.
    pub const fn native(members: &'static [ClassMemberDecl]) -> Self {
        Self {
            members: members.as_ptr(),
            member_count: members.len() as u32,
            birth_shape: ShapeId(0),
            flags: Self::flags_of(members) | CLASS_DECL_DECLARED,
            birth_layout_word: LayoutWord(0),
            instance_layout: std::ptr::null(),
            instance_variants: std::ptr::null(),
            default_derived_initializer: std::ptr::null(),
            prototype_keys: std::ptr::null(),
            prototype_image_keys: std::ptr::null_mut(),
            length: 0,
            instance_field_count: 0,
            instance_keys: std::ptr::null_mut(),
            instance_rep: 0,
            instance_node: std::ptr::null(),
        }
    }

    /// Literal-only declarations have no declared constructor/prototype identity.
    pub const fn anonymous() -> Self {
        Self {
            flags: CLASS_DECL_ANONYMOUS,
            ..Self::native(&[])
        }
    }

    /// The compiler's static class record ([`CLASS_DECL_RECORD`]).
    #[inline]
    pub(crate) fn is_record(&self) -> bool {
        self.flags & CLASS_DECL_RECORD != 0
    }

    /// The record's string member order of instance member `name`: the least
    /// definition order of the named method members (a later duplicate
    /// redefines the property without moving it). `None` when this is no
    /// record or no named method is called `name`.
    pub(crate) fn record_method_order(&self, name: &[u8]) -> Option<u32> {
        if !self.is_record() {
            return None;
        }
        let members = self.members();
        let mut order: Option<u32> = None;
        for m in members {
            if m.is_method() && m.name_bytes() == Some(name) {
                order = Some(order.map_or(m.definition_order, |o| o.min(m.definition_order)));
            }
        }
        order
    }

    /// The record's spec `.length` of instance method `name`: the installed
    /// one (the latest definition), when the record carries it.
    pub(crate) fn record_method_bind_length(&self, name: &[u8]) -> Option<u32> {
        if !self.is_record() {
            return None;
        }
        let members = self.members();
        let mut best: Option<(u32, Option<u32>)> = None;
        for m in members {
            if m.is_method()
                && m.name_bytes() == Some(name)
                && best.is_none_or(|(order, _)| m.definition_order >= order)
            {
                best = Some((m.definition_order, m.set_length()));
            }
        }
        best.and_then(|(_, length)| length)
    }

    pub(crate) fn is_anonymous(&self) -> bool {
        self.flags & CLASS_DECL_ANONYMOUS != 0
    }

    pub(crate) fn is_declared(&self) -> bool {
        self.semantic_role() & CLASS_DECL_DECLARED != 0
    }

    /// A ClassDeclaration denotes a declared identity unless explicitly
    /// marked anonymous. Other summary flags do not erase that identity.
    fn semantic_role(&self) -> u32 {
        match self.flags & CLASS_DECL_ROLE_MASK {
            0 => CLASS_DECL_DECLARED,
            role => role,
        }
    }

    /// The summary flags of `members`.
    pub const fn flags_of(members: &[ClassMemberDecl]) -> u32 {
        let mut flags = 0;
        let mut i = 0;
        while i < members.len() {
            let m = &members[i];
            if m.kind == CLASS_MEMBER_GETTER || m.kind == CLASS_MEMBER_SETTER {
                flags |= CLASS_DECL_HAS_ACCESSORS;
            }
            if m.name.is_null() {
                flags |= CLASS_DECL_HAS_COMPUTED;
            }
            i += 1;
        }
        flags
    }

    /// The members, in definition order.
    #[inline]
    pub fn members(&self) -> &[ClassMemberDecl] {
        if self.members.is_null() || self.member_count == 0 {
            return &[];
        }
        // SAFETY: `members` addresses `member_count` declarations that live
        // as long as the image.
        unsafe { std::slice::from_raw_parts(self.members, self.member_count as usize) }
    }

    /// Does any member wait for its class definition to name it?
    #[inline]
    pub(crate) fn has_computed_members(&self) -> bool {
        self.flags & CLASS_DECL_HAS_COMPUTED != 0
    }

    /// Does any member declare an accessor half?
    #[inline]
    pub(crate) fn has_accessors(&self) -> bool {
        self.flags & CLASS_DECL_HAS_ACCESSORS != 0
    }

    /// Do two literal members of this declaration have the same name? A
    /// pooled declaration answers from the `name` pointers (the pool has one
    /// string per distinct name), with no byte compare.
    #[inline]
    fn same_literal_name(&self, a: &ClassMemberDecl, b: &ClassMemberDecl) -> bool {
        if self.flags & CLASS_DECL_NAMES_POOLED != 0 {
            a.name == b.name
        } else {
            a.name_bytes() == b.name_bytes()
        }
    }
}

impl ClassMemberDecl {
    /// A native class's method `name` running `code` (`fn(this, args..)`).
    pub const fn native_method(name: &'static str, code: *const u8, param_count: u32) -> Self {
        Self {
            name: name.as_ptr(),
            code,
            entry: std::ptr::null(),
            name_len: name.len() as u32,
            definition_order: 0,
            param_count,
            kind: CLASS_MEMBER_METHOD,
            flags: CLASS_MEMBER_NAME_UTF8,
            set_length: -1,
        }
    }

    /// A native class's accessor half `name` running `code`.
    pub const fn native_accessor(name: &'static str, code: *const u8, setter: bool) -> Self {
        Self {
            name: name.as_ptr(),
            code,
            entry: std::ptr::null(),
            name_len: name.len() as u32,
            definition_order: 0,
            param_count: setter as u32,
            kind: if setter {
                CLASS_MEMBER_SETTER
            } else {
                CLASS_MEMBER_GETTER
            },
            flags: CLASS_MEMBER_NAME_UTF8,
            set_length: if setter { 1 } else { -1 },
        }
    }

    /// Is the member keyed by a symbol the compiler knows
    /// ([`CLASS_MEMBER_NAME_SYMBOL`])? Such a member has no string name.
    #[inline]
    pub fn is_symbol_named(&self) -> bool {
        self.flags & CLASS_MEMBER_NAME_SYMBOL != 0 && !self.name.is_null()
    }

    /// The symbol a known-symbol member is keyed by.
    pub fn symbol_key(&self) -> Option<usize> {
        if !self.is_symbol_named() {
            return None;
        }
        // SAFETY: `name` addresses `name_len` bytes of the image.
        let bytes = unsafe { std::slice::from_raw_parts(self.name, self.name_len as usize) };
        let key = std::str::from_utf8(bytes).ok()?;
        Some(crate::symbol::declared_symbol(key)).filter(|&s| s != 0)
    }

    /// The literal name's bytes, `None` for a computed member or one keyed
    /// by a symbol.
    #[inline]
    pub fn name_bytes(&self) -> Option<&[u8]> {
        if self.name.is_null() || self.flags & CLASS_MEMBER_NAME_SYMBOL != 0 {
            return None;
        }
        // SAFETY: `name` addresses `name_len` bytes of the image.
        Some(unsafe { std::slice::from_raw_parts(self.name, self.name_len as usize) })
    }

    /// The literal name, `None` for a computed member (or one that is not
    /// UTF-8, which names no member). A name the emitter proved UTF-8
    /// ([`CLASS_MEMBER_NAME_UTF8`]) is not validated again.
    #[inline]
    pub fn literal_name(&self) -> Option<&str> {
        let bytes = self.name_bytes()?;
        if self.flags & CLASS_MEMBER_NAME_UTF8 != 0 {
            // SAFETY: the emitter proved the bytes valid UTF-8.
            return Some(unsafe { std::str::from_utf8_unchecked(bytes) });
        }
        std::str::from_utf8(bytes).ok()
    }

    #[inline]
    pub fn is_method(&self) -> bool {
        self.kind == CLASS_MEMBER_METHOD
    }

    #[inline]
    pub fn is_accessor(&self) -> bool {
        self.kind == CLASS_MEMBER_GETTER || self.kind == CLASS_MEMBER_SETTER
    }

    #[inline]
    pub fn has_synthetic_arguments(&self) -> bool {
        self.flags & CLASS_MEMBER_SYNTHETIC_ARGUMENTS != 0
    }

    #[inline]
    pub fn has_rest(&self) -> bool {
        self.flags & CLASS_MEMBER_REST != 0
    }

    #[inline]
    pub fn set_length(&self) -> Option<u32> {
        u32::try_from(self.set_length).ok()
    }
}

/// Class ids below this index the image's dense array directly; the rest
/// (native and synthetic bands, test ids) live in its sorted spill.
const DENSE_DECLARATIONS: u32 = 1 << 16;

/// One image's class id -> declaration address index.
///
/// R-CLASS-DECL-IMAGE: `dense` starts as the program table's declaration
/// array (borrowed image data, [`install_image_declarations`]); the first
/// runtime write to a dense id (a native, dynamic or test registration)
/// copies it to the Rust heap. Both happen under the image's
/// [`CLASS_DECLARATIONS`] write lock; a reader copies a declaration address
/// out under the read lock (`get`) or iterates while it holds the read guard
/// (`declarations`, `entries` borrow the index), so no reader keeps a
/// reference into the array across the copy. The declarations themselves
/// are `'static` either way.
#[derive(Default)]
pub struct ClassDeclarationIndex {
    dense: std::borrow::Cow<'static, [usize]>,
    spill: Vec<(u32, usize)>,
}

impl ClassDeclarationIndex {
    fn get(&self, class_id: u32) -> Option<&'static ClassDeclaration> {
        let addr = if class_id < DENSE_DECLARATIONS {
            self.dense.get(class_id as usize).copied().unwrap_or(0)
        } else {
            match self.spill.binary_search_by_key(&class_id, |e| e.0) {
                Ok(i) => self.spill[i].1,
                Err(_) => 0,
            }
        };
        // SAFETY: only registered declaration addresses are stored.
        (addr != 0).then(|| unsafe { &*(addr as *const ClassDeclaration) })
    }

    fn set(
        &mut self,
        class_id: u32,
        decl: &'static ClassDeclaration,
    ) -> Result<(), ClassRoleConflict> {
        let role = decl.semantic_role();
        if role == CLASS_DECL_ROLE_MASK
            || self
                .get(class_id)
                .is_some_and(|old| old.semantic_role() != role)
        {
            return Err(ClassRoleConflict { class_id });
        }
        let addr = decl as *const ClassDeclaration as usize;
        if class_id < DENSE_DECLARATIONS {
            let i = class_id as usize;
            let dense = self.dense.to_mut();
            if dense.len() <= i {
                dense.resize(i + 1, 0);
            }
            dense[i] = addr;
        } else {
            match self.spill.binary_search_by_key(&class_id, |e| e.0) {
                Ok(i) => self.spill[i].1 = addr,
                Err(i) => self.spill.insert(i, (class_id, addr)),
            }
        }
        Ok(())
    }

    /// Every registered declaration (census).
    pub(crate) fn declarations(&self) -> impl Iterator<Item = &'static ClassDeclaration> + '_ {
        self.dense
            .iter()
            .copied()
            .chain(self.spill.iter().map(|e| e.1))
            .filter(|&a| a != 0)
            // SAFETY: only registered declaration addresses are stored.
            .map(|a| unsafe { &*(a as *const ClassDeclaration) })
    }

    /// Every registered declaration with its class id, in class id order.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (u32, &'static ClassDeclaration)> + '_ {
        self.dense
            .iter()
            .enumerate()
            .map(|(i, &a)| (i as u32, a))
            .chain(self.spill.iter().copied())
            .filter(|&(_, a)| a != 0)
            // SAFETY: only registered declaration addresses are stored.
            .map(|(id, a)| (id, unsafe { &*(a as *const ClassDeclaration) }))
    }
}

/// R-CLASS-DECL-IMAGE: the first bind of a program image makes its table's
/// declaration array the image's dense index. Module init registers no
/// compiled declaration, so the index holds none yet.
pub(crate) fn install_image_declarations(program: &crate::codegen_abi::PerryProgramTableV1) {
    if program.declarations.is_null() || program.class_decl_end == 0 {
        return;
    }
    // SAFETY: the driver emits `class_decl_end` addresses of static
    // declaration constants (or null) at `declarations`.
    let image: &'static [usize] = unsafe {
        std::slice::from_raw_parts(
            program.declarations.cast::<usize>(),
            program.class_decl_end as usize,
        )
    };
    let mut index = CLASS_DECLARATIONS
        .write()
        .unwrap_or_else(|p| p.into_inner());
    assert!(
        index.dense.iter().all(|&a| a == 0),
        "a compiled class declaration was registered before its program image was bound"
    );
    index.dense = std::borrow::Cow::Borrowed(image);
}

/// The program's surfaced class ids (sorted): the image declarations whose
/// surface is an unbuilt holder word ([`declaration_surfaced`]).
fn image_surfaced(program: &crate::codegen_abi::PerryProgramTableV1) -> &'static [u32] {
    if program.surfaced.is_null() {
        return &[];
    }
    // SAFETY: the driver emits `surfaced_count` ids at `surfaced`.
    unsafe { std::slice::from_raw_parts(program.surfaced, program.surfaced_count as usize) }
}

/// R-CLASS-DECL-IMAGE: after its seeds, each agent writes the unbuilt holder
/// word of every surfaced image declaration that has none (the
/// `publish_unbuilt_holder` rule). One path for every agent: primary,
/// worker, external-gc, a restarted run. An imaged declaration needs no
/// registered-id entry: it is a record (`is_class_id_registered`).
pub(crate) fn publish_image_holders(program: &crate::codegen_abi::PerryProgramTableV1) {
    for &class_id in image_surfaced(program) {
        let pid = crate::object::shapes::PROTO_ID_CLASS | u64::from(class_id);
        if crate::object::shapes::identity_prototype_word(pid) == 0 {
            crate::object::shapes::write_identity_word(pid, crate::value::TAG_UNDEFINED);
        }
    }
    if crate::object::canonical_keys::static_seed::seed_image_verifies() {
        verify_image_holders(program);
    }
}

/// `PERRY_SEED_IMAGE_VERIFY`: every image declaration against the runtime
/// rule: listed exactly when [`declaration_surfaced`], a record, and its
/// word an unbuilt holder (or a prototype a restarted run kept) when listed,
/// never an unbuilt holder when not. Aborts on a difference.
fn verify_image_holders(program: &crate::codegen_abi::PerryProgramTableV1) {
    let surfaced = image_surfaced(program);
    let mut declarations = 0usize;
    for class_id in 1..program.class_decl_end {
        let Some(decl) = class_declaration(class_id) else {
            continue;
        };
        declarations += 1;
        let listed = surfaced.binary_search(&class_id).is_ok();
        let word = crate::object::shapes::identity_prototype_word(
            crate::object::shapes::PROTO_ID_CLASS | u64::from(class_id),
        );
        let ok = listed == declaration_surfaced(decl)
            && decl.is_record()
            && if listed {
                word != 0
            } else {
                word != crate::value::TAG_UNDEFINED
            };
        if !ok {
            eprintln!(
                "perry-seed-image: class {class_id} holder word {word:#x} listed={listed} surfaced={} record={} differs from its declaration",
                declaration_surfaced(decl),
                decl.is_record()
            );
            std::process::abort();
        }
    }
    eprintln!(
        "perry-seed-image: class holders verified ({declarations} declarations, {} surfaced)",
        surfaced.len()
    );
}

/// The word a class identity is born with: an unbuilt holder for a
/// surfaced declaration, else empty. Whoever clears a class word writes this
/// back (a prune of a dead prototype, a realm forget), so a cleared word
/// means what it meant before the class's first prototype existed.
pub(crate) fn class_identity_birth_word(class_id: u32) -> u64 {
    if class_declaration(class_id).is_some_and(declaration_surfaced) {
        crate::value::TAG_UNDEFINED
    } else {
        0
    }
}

/// Debug check for the post-trace prune, which reads this index
/// ([`class_identity_birth_word`]): no path holds the CLASS_DECLARATIONS
/// write guard across a GC allocation. A worker sharing the image may hold it
/// for a moment (a registration touches only the Rust heap), so the read must
/// become available; a guard this thread holds never would.
#[cfg(debug_assertions)]
pub(crate) fn debug_assert_declarations_readable() {
    let start = std::time::Instant::now();
    loop {
        match CLASS_DECLARATIONS.try_read() {
            Ok(_) | Err(std::sync::TryLockError::Poisoned(_)) => return,
            Err(std::sync::TryLockError::WouldBlock) => {
                assert!(
                    start.elapsed() < std::time::Duration::from_secs(5),
                    "CLASS_DECLARATIONS write guard held across a GC allocation (post-trace prune)"
                );
                std::thread::yield_now();
            }
        }
    }
}

/// The calling thread's image's declaration index (#8546).
pub static CLASS_DECLARATIONS: crate::object::class_image::ImageTable<
    std::sync::RwLock<ClassDeclarationIndex>,
> = crate::object::class_image::ImageTable::new(|image| &image.declarations);

/// The declaration of class `class_id`, if one was registered.
#[inline]
pub(crate) fn class_declaration(class_id: u32) -> Option<&'static ClassDeclaration> {
    if class_id == 0 {
        return None;
    }
    CLASS_DECLARATIONS.read().ok()?.get(class_id)
}

/// See `perry_abi::layouts::CLASS_DECL_INLINE_WIDTH_SHIFT`. `None` before the
/// class is declared.
pub(crate) fn declared_inline_width(class_id: u32) -> Option<u32> {
    class_declaration(class_id).map(|decl| {
        decl.flags >> perry_abi::layouts::CLASS_DECL_INLINE_WIDTH_SHIFT
            & perry_abi::layouts::CLASS_DECL_INLINE_WIDTH_MAX
    })
}

crate::cteval!(static);
/// Register class `class_id`'s declaration: module init calls this once per
/// class declaration with the address of the class's image constant (a
/// native class with a Rust `static`).
///
/// # Safety
/// `decl` is null or addresses a [`ClassDeclaration`] that, with everything
/// it points at, lives as long as the image.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_class_declaration(
    class_id: u32,
    decl: *const ClassDeclaration,
) {
    if class_id == 0 || decl.is_null() {
        return;
    }
    debug_assert_eq!(
        (*decl).birth_shape != ShapeId(0),
        (*decl).birth_layout_word != LayoutWord(0)
    );
    if let Err(error) = register_class_declaration(class_id, &*decl) {
        reject_role_conflict(error);
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REGISTER_CLASS_DECLARATION: unsafe extern "C" fn(u32, *const ClassDeclaration) =
    js_register_class_declaration;

/// An explicit numeric id cannot name both a literal and a declared class.
/// Compiler classes share one allocation space; a native conflict is an error.
#[derive(Debug, PartialEq)]
pub(crate) struct ClassRoleConflict {
    pub(crate) class_id: u32,
}

impl std::fmt::Display for ClassRoleConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Perry class descriptor registration error: class id {} reused for anonymous and declared roles",
            self.class_id
        )
    }
}

fn reject_role_conflict(error: ClassRoleConflict) -> ! {
    eprintln!("{error}");
    std::process::abort()
}

/// The descriptor registration used by codegen and native callers. Returning
/// an error leaves the previous descriptor and its surface intact.
pub(crate) fn register_class_declaration(
    class_id: u32,
    decl: &'static ClassDeclaration,
) -> Result<(), ClassRoleConflict> {
    CLASS_DECLARATIONS.write().unwrap().set(class_id, decl)?;
    declaration_registered(class_id, decl, &[]);
    Ok(())
}

/// Name registration supplies identity even for an empty native class.
/// Existing compiler descriptors already carry it and require no allocation.
pub(crate) fn register_declared_identity(class_id: u32) -> Result<(), ClassRoleConflict> {
    if class_id == 0 {
        return Ok(());
    }
    let mut index = CLASS_DECLARATIONS.write().unwrap();
    let previous = index.get(class_id);
    if previous.is_some_and(ClassDeclaration::is_anonymous) {
        return Err(ClassRoleConflict { class_id });
    }
    if previous.is_some_and(ClassDeclaration::is_declared) {
        return Ok(());
    }
    let decl = Box::leak(Box::new(ClassDeclaration {
        flags: previous.map_or(0, |d| d.flags) | CLASS_DECL_DECLARED,
        ..previous.copied().unwrap_or(ClassDeclaration::native(&[]))
    }));
    index.set(class_id, decl)
}

#[cfg(test)]
pub(crate) unsafe fn test_declare_anonymous(class_id: u32) {
    static ANONYMOUS: ClassDeclaration = ClassDeclaration::anonymous();
    js_register_class_declaration(class_id, &ANONYMOUS);
}

/// ID-only registration/introspection. Receiver hot paths use shape identity.
#[cfg(test)]
pub(crate) fn class_is_anonymous(class_id: u32) -> bool {
    class_declaration(class_id).is_some_and(ClassDeclaration::is_anonymous)
}

/// The surface effects of a registered declaration: a class with a method
/// or a public accessor publishes its unbuilt holder, and a public accessor
/// reaches a prototype that already exists. `previous` is the declaration
/// this one replaces (tests extend a class member by member).
/// Does registering `decl` publish its class (a registered id, and the
/// holder word when [`declaration_surfaced`])? A declared class, or one with
/// a literal-named method or public accessor.
fn declaration_publishes(decl: &ClassDeclaration) -> bool {
    if decl.is_declared() {
        return true;
    }
    let members = decl.members();
    for member in members {
        let Some(name) = member.literal_name() else {
            continue;
        };
        if member.is_method() || !name.starts_with('#') {
            return true;
        }
    }
    false
}

/// R-CLASS-DECL-IMAGE: the one surface rule: registering `decl` writes the
/// unbuilt holder word of its class. The compiler's
/// `layout_ordinals::declaration_surfaced` lists the same classes (every
/// compiled class is declared or anonymous; verify mode checks the two).
pub(crate) fn declaration_surfaced(decl: &ClassDeclaration) -> bool {
    declaration_publishes(decl) && (!decl.is_anonymous() || decl.is_declared())
}

fn declaration_registered(class_id: u32, decl: &ClassDeclaration, previous: &[ClassMemberDecl]) {
    let members = decl.members();
    if declaration_publishes(decl) {
        super::registration::publish_unbuilt_holder(class_id, declaration_surfaced(decl));
    }
    let mut noted: Vec<&str> = Vec::new();
    for member in members {
        let Some(name) = member.literal_name() else {
            continue;
        };
        if !member.is_accessor() || name.starts_with('#') || noted.contains(&name) {
            continue;
        }
        noted.push(name);
        let newly_declared = !previous
            .iter()
            .any(|p| p.is_accessor() && p.literal_name() == Some(name));
        super::decl_accessors::note_instance_accessor_registered(class_id, name, newly_declared);
    }
}

// ---------------------------------------------------------------------------
// Evaluated names of computed members: traced slots on the class holder.
// ---------------------------------------------------------------------------

/// The holder-internal key of the property key (a string or a symbol) the
/// latest evaluation gave the computed member with source-order token
/// `order` (see [`super::state::class_declaration_value_key`] for the
/// namespace). The key itself, not just its string name, is kept: a realm
/// that inherits this evaluation (`inherited_evaluation.rs`) re-registers
/// the member under the same key.
fn computed_name_key(order: u32) -> String {
    format!("\u{1}k:{order}")
}

/// The holder-internal key of the birth's resume position: the index of the
/// first member the decl prototype does not hold yet because an earlier
/// computed member had no name when it was born.
const RESUME_KEY: &str = "\u{1}r";

/// What a member is called on its class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MemberName {
    /// A string-keyed member.
    Str(Vec<u8>),
    /// A computed member whose key evaluated to a symbol: not a string
    /// member (its own tables hold it).
    NotAString,
    /// A computed member whose key the definition has not evaluated.
    Unnamed,
}

/// The internal own key of a per-evaluation class object holding the names
/// its definition gave the class's computed members: an array with one
/// element per computed member, in declaration order (its property key,
/// `undefined` before the definition reached it).
pub(crate) const CLASS_COMPUTED_NAMES_KEY: &[u8] = b"#<perry:class-computed-names>";

crate::perry_thread_local! {
    /// The computed-member names of the evaluation whose prototype this
    /// thread is building, innermost last: `(class id, names by ordinal)`.
    /// Plain Rust data copied off the evaluation's class object, so it holds
    /// no heap pointer.
    static EVALUATION_NAMES: std::cell::RefCell<Vec<(u32, Vec<MemberName>)>> =
        std::cell::RefCell::new(Vec::new());
}

/// Pops the names [`enter_evaluation_names`] pushed.
pub(crate) struct EvaluationNamesScope(());

impl Drop for EvaluationNamesScope {
    fn drop(&mut self) {
        EVALUATION_NAMES.with(|names| {
            names.borrow_mut().pop();
        });
    }
}

/// While the returned scope lives, the computed members of `class_id` are
/// called what evaluation class object `class` named them. `None` (nothing
/// entered) when the evaluation keeps no names: its definition named them on
/// the class holder.
///
/// # Safety
/// `class` is a live class object.
pub(crate) unsafe fn enter_evaluation_names(
    class: *const ObjectHeader,
    class_id: u32,
) -> Option<EvaluationNamesScope> {
    if !class_has_computed_members(class_id) {
        return None;
    }
    let names = super::class_object_own_field_bytes(class, CLASS_COMPUTED_NAMES_KEY)?;
    let names = crate::JSValue::from_bits(names.to_bits());
    if !names.is_pointer() {
        return None;
    }
    let arr = names.as_pointer::<crate::ArrayHeader>();
    let len = crate::array::js_array_length(arr);
    let mut out = Vec::with_capacity(len as usize);
    for i in 0..len {
        // Derive the dispatch alias from the evaluation's actual key.
        out.push(member_name_of_value(
            crate::array::js_array_get_f64(arr, i),
            true,
        ));
    }
    EVALUATION_NAMES.with(|names| names.borrow_mut().push((class_id, out)));
    Some(EvaluationNamesScope(()))
}

/// The instance-member name a computed key that evaluated to symbol
/// `sym_key` gives its member: a WELL-KNOWN symbol's synthetic method name —
/// e.g. the minified `[(gm = new WeakMap, Symbol.asyncIterator)]() {…}` comma
/// form, whose key expression the lowering can't see through statically,
/// must land in the same synthetic slot the static `[Symbol.asyncIterator]`
/// lowering uses (every consumer — GetIterator(async), the #5128 symbol-read
/// binder, `js_to_primitive`, the using-block desugar — resolves these by
/// that name on the class) — or no string name at all.
pub(crate) fn member_name_of_symbol(sym_key: usize) -> MemberName {
    let alias = [
        ("iterator", "@@iterator"),
        ("asyncIterator", "@@asyncIterator"),
        ("toPrimitive", "@@toPrimitive"),
        ("dispose", "__perry_dispose__"),
        ("asyncDispose", "__perry_async_dispose__"),
    ]
    .iter()
    .find_map(|(wk, method_name)| {
        let s = crate::symbol::well_known_symbol(wk);
        (!s.is_null() && s as usize == sym_key).then_some(*method_name)
    })
    .or_else(|| {
        (sym_key == crate::symbol::inspect_custom_symbol_ptr())
            .then_some("__perry_inspect_custom__")
    });
    match alias {
        Some(name) => MemberName::Str(name.as_bytes().to_vec()),
        None => MemberName::NotAString,
    }
}

/// The [`MemberName`] a kept value stands for: a property key the
/// definition evaluated (string or symbol) for a method (`method`) or an
/// accessor half, a kept string name, `null` for a member with no string
/// name, `undefined` for none yet.
fn member_name_of_value(value: f64, method: bool) -> MemberName {
    let js = crate::JSValue::from_bits(value.to_bits());
    if js.is_undefined() {
        return MemberName::Unnamed;
    }
    // SAFETY: a value read from a traced slot.
    if js.is_pointer() && unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        // SAFETY: as above; a symbol value.
        let sym_key = unsafe { crate::symbol::sym_key_from_f64(value) };
        if !method {
            // An accessor half under a symbol has no string name.
            return MemberName::NotAString;
        }
        return member_name_of_symbol(sym_key);
    }
    if !js.is_any_string() {
        return MemberName::NotAString;
    }
    let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    // SAFETY: a string value read from a traced slot.
    match unsafe { crate::string::js_string_key_bytes(js, &mut buf) } {
        Some(bytes) => MemberName::Str(bytes.to_vec()),
        None => MemberName::NotAString,
    }
}

/// The value kept for `name`.
fn member_name_value(name: &MemberName) -> f64 {
    match name {
        MemberName::Str(s) => {
            let _no_move = crate::gc::GcSuppressScope::new();
            let string = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            f64::from_bits(crate::value::JSValue::string_ptr(string).bits())
        }
        MemberName::NotAString => f64::from_bits(crate::value::TAG_NULL),
        MemberName::Unnamed => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// The ordinal of computed member `member` among `decl`'s computed members.
fn computed_ordinal(decl: &ClassDeclaration, member: &ClassMemberDecl) -> Option<usize> {
    decl.members()
        .iter()
        .filter(|m| m.name.is_null())
        .position(|m| std::ptr::eq(m, member))
}

/// The evaluated name of computed member `member` of class `class_id`.
fn computed_member_name(class_id: u32, member: &ClassMemberDecl) -> MemberName {
    let scoped = EVALUATION_NAMES.with(|names| {
        let names = names.borrow();
        let (scope_class, scope_names) = names.last()?;
        if *scope_class != class_id {
            return None;
        }
        let ordinal = computed_ordinal(class_declaration(class_id)?, member)?;
        Some(
            scope_names
                .get(ordinal)
                .cloned()
                .unwrap_or(MemberName::Unnamed),
        )
    });
    if let Some(name) = scoped {
        return name;
    }
    match computed_key_value(class_id, member.definition_order) {
        Some(value) => member_name_of_value(value, member.is_method()),
        None => MemberName::Unnamed,
    }
}

/// The property key the latest evaluation of class `class_id`'s definition
/// visible to this agent gave computed member `definition_order`, if any.
///
/// A realm that inherits its spawner's evaluation (a `perry/thread` worker)
/// has its holder named when the holder is minted, so an unminted holder
/// of such a class is minted here rather than read as "never evaluated".
pub(crate) fn computed_key_value(class_id: u32, definition_order: u32) -> Option<f64> {
    let holder = match crate::object::class_value::class_value_if_minted(class_id) {
        Some(holder) => holder,
        None if super::inherited_evaluation::inherits_class(class_id) => {
            crate::object::class_value::class_value_ptr(class_id)
        }
        None => return None,
    };
    // SAFETY: this agent's live class function object.
    unsafe {
        crate::closure::props::state_internal_get(
            holder as usize,
            &computed_name_key(definition_order),
        )
    }
}

/// The name of `member` of class `class_id`.
pub(crate) fn class_member_name(class_id: u32, member: &ClassMemberDecl) -> MemberName {
    if let Some(sym) = member.symbol_key() {
        // The dispatch alias (`@@iterator`) until those consumers read the
        // prototype's symbol key (THR1 b2).
        return member_name_of_symbol(sym);
    }
    match member.name_bytes() {
        Some(bytes) => MemberName::Str(bytes.to_vec()),
        None => computed_member_name(class_id, member),
    }
}

/// Does `member` of `class_id` have the name `name`?
#[inline]
fn member_is_named(class_id: u32, member: &ClassMemberDecl, name: &[u8]) -> bool {
    if member.is_symbol_named() {
        return matches!(class_member_name(class_id, member), MemberName::Str(s) if s == name);
    }
    match member.name_bytes() {
        Some(literal) => literal == name,
        None => matches!(computed_member_name(class_id, member), MemberName::Str(s) if s == name),
    }
}

/// Where the method `name` of class `class_id` is declared, when its last
/// definition is one, and how many members there are. A private accessor and
/// a public method spelled `#x` are two members.
pub(crate) fn class_method_decl_index_bytes(class_id: u32, name: &[u8]) -> Option<(usize, usize)> {
    let decl = class_declaration(class_id)?;
    let is_private = name.starts_with(b"#");
    let members = decl.members();
    members
        .iter()
        .rposition(|m| (m.is_method() || !is_private) && member_is_named(class_id, m, name))
        .filter(|&index| members[index].is_method())
        .map(|index| (index, members.len()))
}

/// The method `name` of class `class_id`, when its last definition is one.
#[cfg(test)]
pub(crate) fn class_method_decl(class_id: u32, name: &str) -> Option<&'static ClassMemberDecl> {
    class_method_decl_bytes(class_id, name.as_bytes())
}

pub(crate) fn class_method_decl_bytes(
    class_id: u32,
    name: &[u8],
) -> Option<&'static ClassMemberDecl> {
    let (index, _) = class_method_decl_index_bytes(class_id, name)?;
    class_method_decl_at(class_id, index as u32)
}

/// The accessor `name` of class `class_id` as declared: each half from the
/// last member declaring it, and the setter's spec `.length`. A method of the
/// same name replaces the halves declared before it.
pub(crate) fn class_accessor_decl(class_id: u32, name: &str) -> Option<AccessorDecl> {
    class_accessor_decl_bytes(class_id, name.as_bytes())
}

pub(crate) fn class_accessor_decl_bytes(class_id: u32, name: &[u8]) -> Option<AccessorDecl> {
    let decl = class_declaration(class_id)?;
    if !decl.has_accessors() {
        return None;
    }
    let mut out = AccessorDecl::default();
    let mut any = false;
    for member in decl.members() {
        if member.code.is_null() || !member_is_named(class_id, member, name) {
            continue;
        }
        if !member.is_accessor() {
            if !name.starts_with(b"#") {
                out = AccessorDecl::default();
                any = false;
            }
            continue;
        }
        any = true;
        if member.kind == CLASS_MEMBER_SETTER {
            out.set = member.code as usize;
            out.set_length = member.set_length();
        } else {
            out.get = member.code as usize;
        }
    }
    any.then_some(out)
}

/// Index of the first member of `decl` the definition has not named.
pub(super) fn first_unnamed(class_id: u32, decl: &ClassDeclaration) -> Option<usize> {
    if !decl.has_computed_members() {
        return None;
    }
    decl.members()
        .iter()
        .position(|m| m.name.is_null() && computed_member_name(class_id, m) == MemberName::Unnamed)
}

/// No member: the index sentinel of [`DeclAt`].
pub(crate) const NO_MEMBER: u32 = u32::MAX;

/// Where one declared prototype member sits in its class's declaration: the
/// index of the member that supplies a method (the last one declaring the
/// name), or the indices of an accessor's getter and setter halves (the last
/// of each with a body). Found once, while the declaration is walked, and
/// carried to every reader of the member, so none of them searches the
/// declaration by name again.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DeclAt {
    pub method: u32,
    pub get: u32,
    pub set: u32,
}

impl DeclAt {
    const NONE: DeclAt = DeclAt {
        method: NO_MEMBER,
        get: NO_MEMBER,
        set: NO_MEMBER,
    };

    /// Where a name declared as `method` and as the accessor `halves` sits:
    /// the halves after the method are the accessor that replaced it, else
    /// the method replaced them all.
    pub(super) fn last_of(method: DeclAt, halves: DeclAt) -> DeclAt {
        let after = |index: u32| {
            if index != NO_MEMBER && index > method.method {
                index
            } else {
                NO_MEMBER
            }
        };
        let accessor = DeclAt {
            method: NO_MEMBER,
            get: after(halves.get),
            set: after(halves.set),
        };
        if accessor.get == NO_MEMBER && accessor.set == NO_MEMBER {
            method
        } else {
            accessor
        }
    }

    /// The method member's index, if this is a method.
    #[inline]
    pub(crate) fn method_index(self) -> Option<u32> {
        (self.method != NO_MEMBER).then_some(self.method)
    }
}

/// One string-keyed prototype member of a declaration: its name and where it
/// sits.
pub(crate) struct DeclaredMember {
    pub name: Vec<u8>,
    pub at: DeclAt,
    /// The literal member that first declared the name, `None` when a
    /// computed key named it.
    literal: Option<&'static ClassMemberDecl>,
}

/// The string-keyed members of class `class_id` the decl prototype holds
/// (or would hold if born now), each once per kind in declaration order:
/// `(methods, accessors)`. Members from the first one whose computed key the
/// definition has not evaluated onward are left out (a later member only
/// moves the position of a name already listed).
pub(crate) fn class_declared_members(class_id: u32) -> (Vec<DeclaredMember>, Vec<DeclaredMember>) {
    let mut methods: Vec<DeclaredMember> = Vec::new();
    let mut accessors: Vec<DeclaredMember> = Vec::new();
    let Some(decl) = class_declaration(class_id) else {
        return (methods, accessors);
    };
    let end = first_unnamed(class_id, decl).unwrap_or(decl.members().len());
    for (index, member) in decl.members().iter().enumerate() {
        // A symbol-keyed member is not a string-keyed one
        // ([`class_declared_symbol_members`]).
        if member.is_symbol_named() {
            continue;
        }
        let list = if member.is_method() {
            &mut methods
        } else {
            &mut accessors
        };
        let hit = if member.name.is_null() {
            // A computed name is a runtime string: compare its bytes.
            let MemberName::Str(name) = computed_member_name(class_id, member) else {
                continue;
            };
            match list.iter().position(|e| e.name == name) {
                Some(hit) => hit,
                None if index < end => {
                    list.push(DeclaredMember {
                        name,
                        at: DeclAt::NONE,
                        literal: None,
                    });
                    list.len() - 1
                }
                None => continue,
            }
        } else {
            let found = list.iter().position(|e| match e.literal {
                Some(first) => decl.same_literal_name(first, member),
                None => Some(e.name.as_slice()) == member.name_bytes(),
            });
            match found {
                Some(hit) => hit,
                None if index < end => {
                    list.push(DeclaredMember {
                        name: member.name_bytes().unwrap_or_default().to_vec(),
                        at: DeclAt::NONE,
                        literal: Some(member),
                    });
                    list.len() - 1
                }
                None => continue,
            }
        };
        let at = &mut list[hit].at;
        let index = index as u32;
        if member.is_method() {
            at.method = index;
        } else if !member.code.is_null() {
            if member.kind == CLASS_MEMBER_SETTER {
                at.set = index;
            } else {
                at.get = index;
            }
        }
    }
    (methods, accessors)
}

/// One known-symbol prototype member of a declaration: its symbol, whether
/// its last definition is an accessor, whether it was defined as both kinds,
/// and where it sits.
pub(crate) struct DeclaredSymbolMember {
    pub sym: usize,
    pub accessor: bool,
    pub mixed: bool,
    pub at: DeclAt,
}

/// The known-symbol members of class `class_id` the decl prototype holds,
/// each once, by its first definition (the order its symbol keys take after
/// the string keys).
pub(crate) fn class_declared_symbol_members(class_id: u32) -> Vec<DeclaredSymbolMember> {
    let mut out: Vec<DeclaredSymbolMember> = Vec::new();
    let Some(decl) = class_declaration(class_id) else {
        return out;
    };
    for (index, member) in decl.members().iter().enumerate() {
        let Some(sym) = member.symbol_key() else {
            continue;
        };
        let hit = match out.iter().position(|e| e.sym == sym) {
            Some(hit) => hit,
            None => {
                out.push(DeclaredSymbolMember {
                    sym,
                    accessor: member.is_accessor(),
                    mixed: false,
                    at: DeclAt::NONE,
                });
                out.len() - 1
            }
        };
        let e = &mut out[hit];
        if e.accessor != member.is_accessor() {
            e.mixed = true;
            e.accessor = member.is_accessor();
        }
        let index = index as u32;
        if member.is_method() {
            e.at.method = index;
        } else if !member.code.is_null() {
            if member.kind == CLASS_MEMBER_SETTER {
                e.at.set = index;
            } else {
                e.at.get = index;
            }
        }
    }
    out
}

/// How many members class `class_id`'s declaration lists.
pub(crate) fn class_member_count(class_id: u32) -> usize {
    class_declaration(class_id).map_or(0, |decl| decl.members().len())
}

/// The method declared at `index` of class `class_id`'s declaration.
#[inline]
pub(crate) fn class_method_decl_at(class_id: u32, index: u32) -> Option<&'static ClassMemberDecl> {
    class_declaration(class_id)?
        .members()
        .get(index as usize)
        .filter(|m| m.is_method())
}

/// The accessor whose halves sit at `at`.
pub(crate) fn class_accessor_decl_at(class_id: u32, at: DeclAt) -> Option<AccessorDecl> {
    let members = class_declaration(class_id)?.members();
    let mut out = AccessorDecl::default();
    let mut any = false;
    if let Some(m) = members.get(at.get as usize) {
        out.get = m.code as usize;
        any = true;
    }
    if let Some(m) = members.get(at.set as usize) {
        out.set = m.code as usize;
        out.set_length = m.set_length();
        any = true;
    }
    any.then_some(out)
}

/// The method of class `class_id` whose closure-convention entry is `entry`,
/// with its name.
pub(crate) fn class_method_decl_by_entry(
    class_id: u32,
    entry: usize,
) -> Option<(Vec<u8>, &'static ClassMemberDecl)> {
    let decl = class_declaration(class_id)?;
    decl.members().iter().rev().find_map(|m| {
        if !m.is_method() || m.entry as usize != entry {
            return None;
        }
        match class_member_name(class_id, m) {
            MemberName::Str(name) => Some((name, m)),
            _ => None,
        }
    })
}

/// The compiler's candidate prototype shape of class `class_id` (0: none).
#[cfg(test)]
pub(crate) fn class_birth_shape(class_id: u32) -> ShapeId {
    class_declaration(class_id).map_or(ShapeId(0), |d| d.birth_shape)
}

/// The immutable layout word of class `class_id`'s declared prototype birth
/// (0: none). Receivers carry words, never identities: a holder or record
/// lookup for the birth layout goes through this, not [`class_birth_shape`].
pub(crate) fn class_birth_word(class_id: u32) -> LayoutWord {
    class_declaration(class_id).map_or(LayoutWord(0), |d| {
        debug_assert_ne!(
            d.birth_layout_word.0,
            perry_abi::LAYOUT_WORD_UNFIXED,
            "a class declaration is read before `main` filled its layout word"
        );
        d.birth_layout_word
    })
}

/// Does class `class_id` declare a computed instance member?
pub(crate) fn class_has_computed_members(class_id: u32) -> bool {
    class_declaration(class_id).is_some_and(ClassDeclaration::has_computed_members)
}

/// After a decl prototype birth of class `class_id`: when a computed member
/// still had no name, record where installation resumes.
pub(crate) fn note_decl_prototype_born(class_id: u32) {
    let Some(decl) = class_declaration(class_id) else {
        return;
    };
    let Some(stop) = first_unnamed(class_id, decl) else {
        return;
    };
    // A realm that inherited a name for this member must hold it by now.
    super::inherited_evaluation::assert_birth_stop_unnamed(class_id, &decl.members()[stop]);
    let Some(holder) = crate::object::class_value::class_value_if_minted(class_id) else {
        return;
    };
    // SAFETY: this agent's live class function object.
    unsafe {
        crate::closure::props::state_internal_set(holder as usize, RESUME_KEY, stop as f64);
    }
}

/// The class definition evaluated computed member `definition_order` of class
/// `class_id` to `name`: keep the name on the holder (minting it), and, when
/// the decl prototype stopped at this member, install it and the members
/// after it up to the next unnamed one.
///
/// A later evaluation of the same declaration renames the member for the
/// evaluations built after it; the decl prototype, which belongs to the
/// evaluation that built it, is not touched again.
pub(crate) fn name_computed_member(class_id: u32, definition_order: u32, name: MemberName) {
    let value = member_name_value(&match name {
        MemberName::Unnamed => MemberName::NotAString,
        other => other,
    });
    name_computed_member_by_key(class_id, definition_order, value);
}

/// [`name_computed_member`] from a declaration's definition, which
/// evaluated the member's key to `property_key` (`ToPropertyKey` done) and
/// `name` for it. The holder keeps a symbol key itself, so that a realm
/// inheriting this evaluation re-registers the member under the same symbol;
/// a string key is kept as its name.
pub(crate) fn name_computed_member_evaluated(
    class_id: u32,
    definition_order: u32,
    name: MemberName,
    property_key: f64,
) {
    // SAFETY: an evaluated property key.
    if unsafe { crate::symbol::js_is_symbol(property_key) } != 0 {
        name_computed_member_by_key(class_id, definition_order, property_key);
    } else {
        name_computed_member(class_id, definition_order, name);
    }
}

/// [`name_computed_member`] keeping `value` (a string name, a symbol key,
/// or `null` for no string name) on the holder.
fn name_computed_member_by_key(class_id: u32, definition_order: u32, value: f64) {
    let Some(decl) = class_declaration(class_id) else {
        return;
    };
    let Some(index) = decl
        .members()
        .iter()
        .position(|m| m.name.is_null() && m.definition_order == definition_order)
    else {
        return;
    };
    let name = member_name_of_value(value, decl.members()[index].is_method());
    let holder = crate::object::class_value::class_value_ptr(class_id) as usize;
    let previous = computed_member_name(class_id, &decl.members()[index]);
    let key = computed_name_key(definition_order);
    // SAFETY: this agent's live class function object.
    unsafe { crate::closure::props::state_internal_set(holder, &key, value) };
    if previous != name && previous != MemberName::Unnamed {
        // The method value kept for the old name described this member under
        // that name; the new one is materialized on demand.
        super::state::class_declaration_value_forget(class_id, index);
    }
    // SAFETY: as above.
    let resume = unsafe { crate::closure::props::state_internal_get(holder, RESUME_KEY) };
    let Some(resume) = resume.map(|r| r as usize) else {
        return;
    };
    if resume != index {
        return;
    }
    let proto = super::state::class_decl_prototype_object(class_id);
    let next = first_unnamed(class_id, decl);
    // SAFETY: as above.
    unsafe {
        match next {
            Some(stop) => {
                crate::closure::props::state_internal_set(holder, RESUME_KEY, stop as f64)
            }
            None => {
                crate::closure::props::state_internal_remove(holder, RESUME_KEY);
            }
        }
    }
    if proto.is_null() {
        return;
    }
    let end = next.unwrap_or(decl.members().len());
    // The string members the prototype holds (a symbol method's dispatch
    // alias and a re-added deleted key are not among them).
    let members: Vec<Vec<u8>> = super::state::class_prototype_member_names(class_id)
        .into_iter()
        .map(|member| member.name)
        .collect();
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto_h = scope.root_raw_mut_ptr(proto);
    let mut installed: Vec<Vec<u8>> = Vec::new();
    let owner = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    for member in &decl.members()[index..end] {
        if super::parent_static::install_prototype_symbol_member(&proto_h, class_id, &owner, member)
        {
            continue;
        }
        let MemberName::Str(name) = class_member_name(class_id, member) else {
            continue;
        };
        if !members.contains(&name) || installed.contains(&name) {
            continue;
        }
        let accessor = class_method_decl_index_bytes(class_id, &name).is_none();
        proto_h.with_mut_ptr(|proto: *mut ObjectHeader| {
            if accessor {
                super::decl_accessors::install_decl_prototype_accessor_bytes(
                    proto, class_id, &name,
                );
            } else {
                crate::object::descriptor_state::clear_accessor_descriptor_bytes(
                    proto as usize,
                    &name,
                );
                super::state::install_class_decl_prototype_method_field(proto, class_id, &name);
            }
        });
        installed.push(name);
    }
}

/// A class EXPRESSION's definition evaluated computed member
/// `definition_order` of template `class_id` to `name` for evaluation class
/// object `owner`: the name is the evaluation's own, kept on its class
/// object, which builds its prototype from it. The template's holder is not
/// touched (no evaluation reads the template's own prototype).
///
/// # Safety
/// `owner` is a live per-evaluation class object of template `class_id`.
pub(crate) unsafe fn name_evaluation_computed_member(
    owner: f64,
    class_id: u32,
    definition_order: u32,
    name: MemberName,
    property_key: f64,
) {
    let Some(decl) = class_declaration(class_id) else {
        return;
    };
    let Some(member) = decl
        .members()
        .iter()
        .find(|m| m.name.is_null() && m.definition_order == definition_order)
    else {
        return;
    };
    let Some(ordinal) = computed_ordinal(decl, member) else {
        return;
    };
    let count = decl.members().iter().filter(|m| m.name.is_null()).count();
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let property_key = scope.root_nanbox_f64(property_key);
    let obj = || {
        crate::JSValue::from_bits(owner.get_nanbox_f64().to_bits()).as_pointer::<ObjectHeader>()
            as *mut ObjectHeader
    };
    let existing = super::class_object_own_field_bytes(obj(), CLASS_COMPUTED_NAMES_KEY)
        .filter(|v| crate::JSValue::from_bits(v.to_bits()).is_pointer());
    let names = match existing {
        Some(v) => scope.root_nanbox_f64(v),
        None => {
            let mut arr = crate::array::js_array_alloc(count as u32);
            for _ in 0..count {
                arr = crate::array::js_array_push_f64(
                    arr,
                    f64::from_bits(crate::value::TAG_UNDEFINED),
                );
            }
            let names = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(arr as i64));
            crate::object::field_get_set::class_object_add_internal_for(
                obj(),
                crate::object::field_get_set::InternalKey::ComputedNames,
                names.get_nanbox_f64(),
            );
            names
        }
    };
    let value = scope.root_nanbox_f64(
        if crate::symbol::js_is_symbol(property_key.get_nanbox_f64()) != 0 {
            property_key.get_nanbox_f64()
        } else {
            member_name_value(&name)
        },
    );
    let arr = crate::JSValue::from_bits(names.get_nanbox_f64().to_bits())
        .as_pointer::<crate::ArrayHeader>() as *mut crate::ArrayHeader;
    crate::array::js_array_set_f64(arr, ordinal as u32, value.get_nanbox_f64());
}

/// The actual key retained by this evaluation for one computed declaration.
pub(crate) unsafe fn evaluation_computed_member_key(
    class: *const ObjectHeader,
    class_id: u32,
    member: &ClassMemberDecl,
) -> Option<f64> {
    let ordinal = computed_ordinal(class_declaration(class_id)?, member)?;
    let names = super::class_object_own_field_bytes(class, CLASS_COMPUTED_NAMES_KEY)?;
    let names = crate::JSValue::from_bits(names.to_bits());
    names.is_pointer().then(|| {
        crate::array::js_array_get_f64(names.as_pointer::<crate::ArrayHeader>(), ordinal as u32)
    })
}

// ---------------------------------------------------------------------------
// Unit tests build their classes member by member through these: each call
// leaks a copy of the class's declaration with one member appended.
// ---------------------------------------------------------------------------

#[cfg(test)]
fn test_counter() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(1 << 30);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Append `member` (its name copied and leaked) to class `class_id`'s
/// declaration and re-register it.
#[cfg(test)]
pub(crate) fn test_declare_member(class_id: u32, name: &[u8], member: ClassMemberDecl) {
    test_declare_member_with(class_id, name, member, true);
}

/// [`test_declare_member`] without the registration's surface effects (the
/// bare declaration record, as a test that seeds metadata directly needs).
#[cfg(test)]
pub(crate) fn test_declare_member_quiet(class_id: u32, name: &[u8], member: ClassMemberDecl) {
    test_declare_member_with(class_id, name, member, false);
}

#[cfg(test)]
fn test_declare_member_with(
    class_id: u32,
    name: &[u8],
    mut member: ClassMemberDecl,
    surface: bool,
) {
    if class_id == 0 {
        return;
    }
    let previous: Vec<ClassMemberDecl> = class_declaration(class_id)
        .map(|d| d.members().to_vec())
        .unwrap_or_default();
    let birth_shape = class_birth_shape(class_id);
    let name: &'static [u8] = Box::leak(name.to_vec().into_boxed_slice());
    member.name = name.as_ptr();
    member.name_len = name.len() as u32;
    if member.definition_order == 0 {
        member.definition_order = test_counter();
    }
    let mut members = previous.clone();
    members.push(member);
    let members: &'static [ClassMemberDecl] = Box::leak(members.into_boxed_slice());
    let decl: &'static ClassDeclaration = Box::leak(Box::new(ClassDeclaration {
        members: members.as_ptr(),
        member_count: members.len() as u32,
        birth_shape,
        flags: ClassDeclaration::flags_of(members)
            | class_declaration(class_id).map_or(0, |d| d.flags & CLASS_DECL_ROLE_MASK),
        birth_layout_word: LayoutWord(0),
        instance_layout: std::ptr::null(),
        instance_variants: std::ptr::null(),
        default_derived_initializer: std::ptr::null(),
        prototype_keys: std::ptr::null(),
        prototype_image_keys: std::ptr::null_mut(),
        length: 0,
        instance_field_count: 0,
        instance_keys: std::ptr::null_mut(),
        instance_rep: 0,
        instance_node: std::ptr::null(),
    }));
    if let Ok(mut index) = CLASS_DECLARATIONS.write() {
        index
            .set(class_id, decl)
            .expect("fixture class role must agree");
    }
    if surface {
        declaration_registered(class_id, decl, &previous);
    }
}

/// Declare class `class_id` with one method per entry of `names`, each
/// named by exactly that pointer (two entries with one pointer share a name
/// as an emitter's pool does), and `pooled` as the emitter's pooling flag.
#[cfg(test)]
pub(crate) fn test_declare_pointer_named(class_id: u32, names: &[&'static [u8]], pooled: bool) {
    let members: Vec<ClassMemberDecl> = names
        .iter()
        .enumerate()
        .map(|(i, name)| ClassMemberDecl {
            name: name.as_ptr(),
            code: std::ptr::dangling::<u8>(),
            entry: std::ptr::null(),
            name_len: name.len() as u32,
            definition_order: 100 + i as u32,
            param_count: 0,
            kind: CLASS_MEMBER_METHOD,
            flags: CLASS_MEMBER_NAME_UTF8,
            set_length: -1,
        })
        .collect();
    let members: &'static [ClassMemberDecl] = Box::leak(members.into_boxed_slice());
    let decl: &'static ClassDeclaration = Box::leak(Box::new(ClassDeclaration {
        members: members.as_ptr(),
        flags: ClassDeclaration::flags_of(members)
            | CLASS_DECL_DECLARED
            | if pooled { CLASS_DECL_NAMES_POOLED } else { 0 },
        ..ClassDeclaration::native(members)
    }));
    CLASS_DECLARATIONS
        .write()
        .expect("declaration index")
        .set(class_id, decl)
        .expect("fixture class role must agree");
}

/// Append a computed member (no name; its definition names it by
/// `definition_order`) to class `class_id`'s declaration.
#[cfg(test)]
pub(crate) fn test_declare_computed_member(
    class_id: u32,
    definition_order: u32,
    mut member: ClassMemberDecl,
) {
    let previous: Vec<ClassMemberDecl> = class_declaration(class_id)
        .map(|d| d.members().to_vec())
        .unwrap_or_default();
    member.name = std::ptr::null();
    member.name_len = 0;
    member.definition_order = definition_order;
    let mut members = previous;
    members.push(member);
    let members: &'static [ClassMemberDecl] = Box::leak(members.into_boxed_slice());
    let decl: &'static ClassDeclaration = Box::leak(Box::new(ClassDeclaration {
        members: members.as_ptr(),
        member_count: members.len() as u32,
        birth_shape: class_birth_shape(class_id),
        flags: ClassDeclaration::flags_of(members)
            | class_declaration(class_id).map_or(0, |d| d.flags & CLASS_DECL_ROLE_MASK),
        birth_layout_word: class_declaration(class_id)
            .map_or(LayoutWord(0), |d| d.birth_layout_word),
        instance_layout: std::ptr::null(),
        instance_variants: std::ptr::null(),
        default_derived_initializer: std::ptr::null(),
        prototype_keys: std::ptr::null(),
        prototype_image_keys: std::ptr::null_mut(),
        length: 0,
        instance_field_count: 0,
        instance_keys: std::ptr::null_mut(),
        instance_rep: 0,
        instance_node: std::ptr::null(),
    }));
    if let Ok(mut index) = CLASS_DECLARATIONS.write() {
        index
            .set(class_id, decl)
            .expect("fixture class role must agree");
    }
}

/// Set class `class_id`'s compiler birth-shape candidate.
#[cfg(test)]
pub(crate) fn test_declare_birth_shape(class_id: u32, shape_id: u32) {
    test_declare_birth_layout(
        class_id,
        shape_id,
        if shape_id == 0 {
            0
        } else {
            crate::object::static_shapes::fixtures::fixture_word(shape_id)
        },
    );
}

/// Set class `class_id`'s compiler birth layout: the identity and the
/// receiver word it was published under (distinct values, as the compiler
/// emits them).
#[cfg(test)]
pub(crate) fn test_declare_birth_layout(class_id: u32, identity: u32, word: u32) {
    let previous: Vec<ClassMemberDecl> = class_declaration(class_id)
        .map(|d| d.members().to_vec())
        .unwrap_or_default();
    let members: &'static [ClassMemberDecl] = Box::leak(previous.into_boxed_slice());
    let decl: &'static ClassDeclaration = Box::leak(Box::new(ClassDeclaration {
        members: members.as_ptr(),
        member_count: members.len() as u32,
        birth_shape: ShapeId(identity),
        flags: ClassDeclaration::flags_of(members)
            | class_declaration(class_id).map_or(0, |d| d.flags & CLASS_DECL_ROLE_MASK),
        birth_layout_word: LayoutWord(word),
        instance_layout: std::ptr::null(),
        instance_variants: std::ptr::null(),
        default_derived_initializer: std::ptr::null(),
        prototype_keys: std::ptr::null(),
        prototype_image_keys: std::ptr::null_mut(),
        length: 0,
        instance_field_count: 0,
        instance_keys: std::ptr::null_mut(),
        instance_rep: 0,
        instance_node: std::ptr::null(),
    }));
    if let Ok(mut index) = CLASS_DECLARATIONS.write() {
        index
            .set(class_id, decl)
            .expect("fixture class role must agree");
    }
}

/// Give the last method `name` of class `class_id` the closure-convention
/// entry `entry`.
#[cfg(test)]
pub(crate) fn test_set_method_entry(class_id: u32, name: &str, entry: usize) {
    let Some(decl) = class_declaration(class_id) else {
        return;
    };
    let mut members = decl.members().to_vec();
    let Some(member) = members
        .iter_mut()
        .rev()
        .find(|m| m.is_method() && m.literal_name() == Some(name))
    else {
        return;
    };
    member.entry = entry as *const u8;
    let members: &'static [ClassMemberDecl] = Box::leak(members.into_boxed_slice());
    let decl: &'static ClassDeclaration = Box::leak(Box::new(ClassDeclaration {
        members: members.as_ptr(),
        member_count: members.len() as u32,
        birth_shape: decl.birth_shape,
        flags: ClassDeclaration::flags_of(members)
            | class_declaration(class_id).map_or(0, |d| d.flags & CLASS_DECL_ROLE_MASK),
        birth_layout_word: decl.birth_layout_word,
        instance_layout: std::ptr::null(),
        instance_variants: std::ptr::null(),
        default_derived_initializer: std::ptr::null(),
        prototype_keys: std::ptr::null(),
        prototype_image_keys: std::ptr::null_mut(),
        length: 0,
        instance_field_count: 0,
        instance_keys: std::ptr::null_mut(),
        instance_rep: 0,
        instance_node: std::ptr::null(),
    }));
    if let Ok(mut index) = CLASS_DECLARATIONS.write() {
        index
            .set(class_id, decl)
            .expect("fixture class role must agree");
    }
}

/// A method member with the given body facts.
#[cfg(test)]
pub(crate) fn test_method_member(
    code: usize,
    param_count: u32,
    synthetic: bool,
    rest: bool,
    entry: usize,
) -> ClassMemberDecl {
    ClassMemberDecl {
        name: std::ptr::null(),
        code: code as *const u8,
        entry: entry as *const u8,
        name_len: 0,
        definition_order: 0,
        param_count,
        kind: CLASS_MEMBER_METHOD,
        flags: if synthetic {
            CLASS_MEMBER_SYNTHETIC_ARGUMENTS
        } else {
            0
        } | if rest { CLASS_MEMBER_REST } else { 0 },
        set_length: -1,
    }
}

/// An accessor half member.
#[cfg(test)]
pub(crate) fn test_accessor_member(
    code: usize,
    setter: bool,
    set_length: Option<u32>,
) -> ClassMemberDecl {
    ClassMemberDecl {
        name: std::ptr::null(),
        code: code as *const u8,
        entry: std::ptr::null(),
        name_len: 0,
        definition_order: 0,
        param_count: u32::from(setter),
        kind: if setter {
            CLASS_MEMBER_SETTER
        } else {
            CLASS_MEMBER_GETTER
        },
        flags: 0,
        set_length: set_length.map_or(-1, |l| l as i16),
    }
}

#[cfg(test)]
#[path = "declarations_tests.rs"]
mod tests;

pub(crate) fn class_birth_layout_request(
    class_id: u32,
) -> Option<crate::codegen_abi::PublishedShape> {
    let d = class_declaration(class_id)?;
    (d.birth_shape != ShapeId(0)).then_some(crate::codegen_abi::PublishedShape {
        identity: d.birth_shape,
        word: d.birth_layout_word,
    })
}
const _: () = assert!(
    std::mem::offset_of!(ClassDeclaration, birth_layout_word)
        == if cfg!(target_pointer_width = "64") {
            crate::codegen_abi::CLASS_DECL_BIRTH_LAYOUT_WORD_OFFSET_LP64
        } else {
            crate::codegen_abi::CLASS_DECL_BIRTH_LAYOUT_WORD_OFFSET_ILP32
        }
);
#[cfg(test)]
#[path = "declarations_role_tests.rs"]
mod role_tests;

impl ClassDeclarationIndex {
    /// Registered declarations (image run capture: logical size).
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
    pub(crate) fn snap_image_len(&self) -> usize {
        self.dense.iter().filter(|&&a| a != 0).count() + self.spill.len()
    }
}
