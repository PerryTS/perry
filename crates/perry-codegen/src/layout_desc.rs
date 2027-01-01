//! Object model step 0 (OBJECT_MODEL_2026-10-13.md §6a): emit the module's
//! layout descriptors and static atoms.
//!
//! Every object-literal expression with static keys is a family (§3.2); its
//! layout is its key sequence, slot = position. One `PerryLayoutDesc` per
//! family goes into the section `perry_layouts`, one `StaticAtom` per key
//! spelling into `perry_atoms` (weak_odr, named by spelling, so the linker
//! keeps one per program and it points at the one image string of that
//! spelling). The runtime (`perry-runtime/src/object/layout_desc.rs`)
//! registers them at startup; layout ids are assigned there, in section
//! order, and written into `desc.layout_id`, which generated code loads.
//!
//! The record types below mirror the runtime's `#[repr(C)]` structs, whose
//! sizes and offsets the runtime pins with const asserts.

pub(crate) mod array_families;
pub(crate) mod create_families;
pub(crate) mod function_families;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use crate::layout_families::{FamilyKey, FamilyLayout as ClassFamilyLayout, ProgramLayouts};
use perry_hir::{Expr, Module as HirModule, Stmt};

use crate::module::LlModule;
use crate::strings::StringPool;

/// `%PerryLayoutDesc`: family, variant, kind, integrity, slot_count,
/// template word, rep, proto, keys, key_count, index_mask, index, class, parent,
/// methods, identity, pad, image keys, then the A1 precompute gc_header_word,
/// the chain image row (null unless the layout carries one), 24 bytes of
/// padding (128 bytes LP64; 112 bytes ILP32, the 8-byte alignment rounding).
pub const DESC_TY: &str = "{ i32, i16, i8, i8, i32, i32, i64, ptr, ptr, i32, i32, ptr, i32, i32, ptr, i32, i32, ptr, i64, ptr, [24 x i8] }";
pub(crate) mod methods;
/// `%PerryLayoutKey`: atom, slot, attrs, pad, off (16 bytes on LP64, 12 on ILP32).
pub const KEY_TY: &str = "{ ptr, i32, i8, i8, i16 }";

/// The descriptor tail after `image_keys`: `gc_header_word` for a layout of
/// `slot_count` slots and no chain image row.
pub(crate) fn desc_tail(
    triple: &str,
    form: crate::target_layout::HeaderForm,
    slot_count: u32,
) -> String {
    desc_tail_with_chain_image(triple, form, slot_count, None)
}

/// [`desc_tail`] of a runtime layout that carries the runtime's chain image
/// row `chain_image` (`perry_chain_image_<ROW>`, perry-runtime
/// `builtin_chain_image`): the descriptor is the row's only reference, so
/// the row is linked exactly when the layout is emitted.
pub(crate) fn desc_tail_with_chain_image(
    triple: &str,
    form: crate::target_layout::HeaderForm,
    slot_count: u32,
    chain_image: Option<&str>,
) -> String {
    use crate::target_layout::layout_gc_header_word;
    format!(
        "i64 {}, ptr {}, [24 x i8] zeroinitializer",
        layout_gc_header_word(triple, form, slot_count),
        chain_image.map_or_else(|| "null".to_string(), |row| format!("@{row}"))
    )
}

/// The `off` field of the key stored in `slot`.
pub(crate) fn key_off(triple: &str, form: crate::target_layout::HeaderForm, slot: u32) -> u64 {
    crate::target_layout::layout_key_off(triple, form, slot)
}
/// `%StaticAtom`: hash, string, kind, pad, index (24 bytes; §6a).
pub const ATOM_TY: &str = "{ i64, ptr, i8, [3 x i8], i32 }";
// Windows atom records share one read-only COFF image with the Rust atoms
// and boundary markers. A writable input would be split into another section.
pub(crate) fn atom_storage(target: &str) -> &'static str {
    if target.contains("windows") {
        "constant"
    } else {
        "global"
    }
}

/// Byte offset of the immutable template LayoutWord in a descriptor.
pub const DESC_LAYOUT_ID_OFFSET: u32 = 12;

/// `PerryLayoutDesc.layout_id` of a layout objects carry (the runtime's
/// `LAYOUT_ID_CARRIED`): registered at startup. Every other descriptor is
/// static data and is emitted with 0.
const LAYOUT_ID_CARRIED: u32 = u32::MAX;

/// Object model step 1 (§3.2): a literal family's first key added after
/// birth. The family is born with a slot for it (`slot`, after the birth
/// keys), and a store through a receiver codegen ties to the family writes
/// that slot and the layout word of the family state that holds it.
///
/// Coexistence: the shape table takes presence from a shape's key list, so
/// "the key is present" is a layout of its own (`desc_global`, registered at
/// startup) until holes in slots are the presence authority (steps 4 and 5).
/// A class the program layouts lay out is past that step: its one layout
/// names the key and the slot's hole says whether it is there
/// ([`AddPresence::Hole`]).
#[derive(Clone, Debug)]
pub(crate) struct FamilyAdd {
    pub key: String,
    pub slot: u32,
    pub presence: AddPresence,
    /// The family's birth key count and birth rep.
    pub birth_keys: u32,
    pub birth_rep: u64,
}

/// What says that an object of the family holds the added key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AddPresence {
    /// The layout word: the descriptor of the state "birth keys + `key`".
    Word(String),
    /// The slot: the class's layout (`layout_families`) names the key, and
    /// the slot holds the hole until the key is stored. Adding the key
    /// leaves the object's layout word alone.
    Hole {
        class_id: u32,
        /// The key is the last of the layout, so no present key can come
        /// after it in the enumeration order when it is added.
        last: bool,
    },
}

/// One carried family state to emit: its keys in slot order.
#[derive(Clone, Debug)]
pub(crate) struct FamilyLayout {
    pub desc_global: String,
    pub keys: Vec<String>,
    pub slot_count: u32,
    pub rep: u64,
    pub array_named: bool,
}

#[derive(Clone, Default)]
struct ModuleFamilies {
    adds: HashMap<String, FamilyAdd>,
    layouts: Vec<FamilyLayout>,
    /// Reads of a family key that are Numbers by construction (expression
    /// addresses of this module's HIR): present on an exact family object,
    /// and every store of the key on that local writes a Number.
    numeric_reads: std::collections::HashSet<usize>,
    /// The module prefix of its array layout descriptors, when it emits them.
    array_prefix: Option<String>,
}

thread_local! {
    /// The module being compiled on this thread (codegen of one module runs
    /// on one thread, as `static_constfn`'s module tables do).
    static MODULE_FAMILIES: RefCell<ModuleFamilies> = RefCell::new(ModuleFamilies::default());
}

/// Install the module's literal families (`codegen/mod.rs`), replacing the
/// previous module's.
pub(crate) fn set_module_families(adds: HashMap<String, FamilyAdd>, layouts: Vec<FamilyLayout>) {
    MODULE_FAMILIES.with(|m| {
        *m.borrow_mut() = ModuleFamilies {
            adds,
            layouts,
            numeric_reads: Default::default(),
            array_prefix: None,
        }
    });
}

/// The module emits array layouts, named with `prefix`.
pub(crate) fn set_array_layout_prefix(prefix: &str) {
    MODULE_FAMILIES.with(|m| m.borrow_mut().array_prefix = Some(prefix.to_owned()));
}

/// The descriptor symbol of a module's array layout `ordinal`.
pub(crate) fn array_layout_symbol(prefix: &str, ordinal: u32) -> String {
    format!("perry_array_layout_{prefix}_{ordinal}")
}

/// The descriptor of array layout `ordinal` when this module emits array
/// layouts.
pub(crate) fn array_layout_desc(ordinal: u32) -> Option<String> {
    MODULE_FAMILIES.with(|m| {
        m.borrow()
            .array_prefix
            .as_deref()
            .map(|prefix| array_layout_symbol(prefix, ordinal))
    })
}

/// Record reads of a family key proven Numbers (`collectors/ptr_shape.rs`).
pub(crate) fn note_family_numeric_reads(reads: impl IntoIterator<Item = usize>) {
    MODULE_FAMILIES.with(|m| m.borrow_mut().numeric_reads.extend(reads));
}

/// Whether the read at `addr` is a family key proven a Number.
pub(crate) fn family_numeric_read(addr: usize) -> bool {
    MODULE_FAMILIES.with(|m| m.borrow().numeric_reads.contains(&addr))
}

/// The family add of class `class_name` when `key` is it.
pub(crate) fn family_add(class_name: &str, key: &str) -> Option<FamilyAdd> {
    MODULE_FAMILIES.with(|m| {
        m.borrow()
            .adds
            .get(class_name)
            .filter(|add| add.key == key)
            .cloned()
    })
}

thread_local! {
    /// Case 2c: the class family descriptors this module's code allocates
    /// from (`lower_call/new_alloc.rs`); [`emit_module_layouts`] declares the
    /// ones another module defines.
    static FAMILY_DESC_USES: RefCell<std::collections::BTreeSet<(u32, Option<usize>)>> =
        const { RefCell::new(std::collections::BTreeSet::new()) };
}

/// The descriptor global of class `class_id`'s family layout, noted as used
/// by this module.
pub(crate) fn note_family_desc_use(class_id: u32) -> String {
    note_family_variant_desc_use(class_id, None)
}

/// The default or creation-variant family descriptor, including a declaration
/// when this module only reads instances created in another module.
pub(crate) fn note_family_variant_desc_use(class_id: u32, variant: Option<usize>) -> String {
    FAMILY_DESC_USES.with(|u| u.borrow_mut().insert((class_id, variant)));
    match variant {
        Some(v) => format!("@perry_layout_class_{class_id}_v{v}"),
        None => format!("@perry_layout_class_{class_id}"),
    }
}

/// The i32 alias of a carried descriptor's `layout_id` word.
pub(crate) fn layout_id_global(desc_global: &str) -> String {
    format!("{desc_global}_id")
}

/// The added key of class `class_name`'s literal family.
pub(crate) fn family_add_of(class_name: &str) -> Option<FamilyAdd> {
    MODULE_FAMILIES.with(|m| m.borrow().adds.get(class_name).cloned())
}

/// Whether `key` spells an atom (the descriptor emitter's test).
pub(crate) use perry_hir::key_is_atom;

/// The section of a record the runtime finds by walking its section (atoms,
/// layout descriptors, the shadow-name descriptor), not by a reference from
/// code. Many of those records have no reference at all: the entry module's
/// coloured-key atoms, the atoms and descriptors of literal families emitted
/// as static data. On ELF the `__start_`/`__stop_` bounds the runtime names
/// keep the whole section through `--gc-sections`; Mach-O has no such rule,
/// and perry links with `-dead_strip`, which dropped every unreferenced record
/// while the runtime's own (`#[used]`) records stayed. The runtime then never
/// seeded those atoms or colours: the program's literal keys got a second,
/// heap atom, and a coloured read of the image atom answered absent (zod's
/// `this.refinement.bind(this)` threw "Bind must be called on a function" on
/// macOS). `no_dead_strip` on the section keeps each record in it.
pub(crate) fn section(triple: &str, elf: &str, mach: &str, win: &str) -> String {
    if triple.contains("apple") {
        format!("{mach},regular,no_dead_strip")
    } else if triple.contains("windows") {
        win.to_string()
    } else {
        elf.to_string()
    }
}

/// The hash of key `key`'s atom (the runtime's property-atom hash), the
/// unknown-receiver probe's operand.
pub(crate) fn atom_hash(key: &str) -> u64 {
    fnv1a(key.as_bytes())
}

pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

thread_local! {
    /// This compile's key colouring (`emit_module_layouts`), read by [`atom`].
    static COLOURS: std::cell::RefCell<crate::layout_families::Colours> =
        const { std::cell::RefCell::new(crate::layout_families::Colours::new()) };
}

/// The colour bits of an image string with text `bytes` (perry-runtime
/// `string::atom_colour`): bits 16..24 the mask bit + 1, bits 24..32 the
/// colour slot; 0 for an uncoloured text or a colour that does not fit.
pub(crate) fn image_colour_flags(bytes: &[u8]) -> u32 {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return 0;
    };
    match COLOURS.with(|c| c.borrow().get(text).copied()) {
        Some((bit, slot)) if bit < 127 && slot < 256 => ((bit + 1) << 16) | (slot << 24),
        _ => 0,
    }
}

/// The static atom global of `key` (emitting it once per module).
pub(crate) fn atom(
    llmod: &mut LlModule,
    strings: &mut StringPool,
    emitted: &mut BTreeMap<String, String>,
    key: &str,
) -> Option<String> {
    let colour = COLOURS.with(|c| c.borrow().get(key).copied());
    if let Some(name) = emitted.get(key) {
        return Some(name.clone());
    }
    let idx = strings.intern(key);
    let entry = strings.entry(idx);
    if entry.is_wtf8 || entry.byte_len == 0 {
        return None;
    }
    let image = crate::codegen::string_pool_image_pointer(entry);
    let spelling: String = key.bytes().map(|b| format!("{b:02x}")).collect();
    let name = format!("perry_atom_{spelling}");
    let sect = section(
        &llmod.target_triple,
        "perry_atoms",
        "__DATA,__perry_atoms",
        ".perryatm$m",
    );
    let atom_storage = atom_storage(&llmod.target_triple);
    llmod.add_coalesced_global(&name, format!(
        "@{name} = weak_odr {atom_storage} {ATOM_TY} {{ i64 {}, ptr {image}, i8 {}, [3 x i8] [i8 {}, i8 0, i8 0], i32 {} }}, section \"{sect}\", align 8",
        fnv1a(key.as_bytes()) as i64,
        crate::runtime_abi::ATOM_KIND_STRING,
        u8::from(colour.is_some()),
        // Object model step 5 (case 2c): a coloured key's (mask bit, slot),
        // the same in every module (one program-wide colouring), so the
        // weak_odr records coalesce to one definition.
        colour.map_or(0, |(bit, slot)| bit | (slot << 8)) as i32
    ));
    emitted.insert(key.to_string(), name.clone());
    Some(name)
}

/// A separate record keeps the program's colour when the linker chooses
/// the runtime's atom definition of the key: a declared global or prototype
/// key, or a name that the runtime's own objects use (`name`, `type`).
/// Both records refer to the same spelling. The seed colours its canonical
/// atom, and `@llvm.used` keeps the record through section collection.
/// The second flag byte distinguishes this metadata from the canonical
/// atom when the Wasm image check walks the linked section.
fn colour_record(llmod: &mut LlModule, strings: &mut StringPool, key: &str) {
    let Some((bit, slot)) = COLOURS.with(|c| c.borrow().get(key).copied()) else {
        return;
    };
    let idx = strings.intern(key);
    let entry = strings.entry(idx);
    if entry.is_wtf8 || entry.byte_len == 0 {
        return;
    }
    let image = crate::codegen::string_pool_image_pointer(entry);
    let spelling: String = key.bytes().map(|b| format!("{b:02x}")).collect();
    let name = format!("perry_colour_atom_{spelling}");
    let sect = section(
        &llmod.target_triple,
        "perry_atoms",
        "__DATA,__perry_atoms",
        ".perryatm$m",
    );
    let atom_storage = atom_storage(&llmod.target_triple);
    llmod.add_coalesced_global(&name, format!(
        "@{name} = weak_odr {atom_storage} {ATOM_TY} {{ i64 {}, ptr {image}, i8 {}, [3 x i8] [i8 1, i8 1, i8 0], i32 {} }}, section \"{sect}\", align 8",
        fnv1a(key.as_bytes()) as i64,
        crate::runtime_abi::ATOM_KIND_STRING,
        bit | (slot << 8)
    ));
    // No code names the record: without a use the link collects it with
    // its section (ELF `-z start-stop-gc`).
    llmod.add_used_global(&name);
}

/// The static atom global of a class family's key `key`.
fn family_atom(
    llmod: &mut LlModule,
    strings: &mut StringPool,
    emitted: &mut BTreeMap<String, String>,
    module_prefix: &str,
    key: &FamilyKey,
) -> Option<String> {
    let FamilyKey::Symbol(spelling) = key else {
        return atom(llmod, strings, emitted, key.spelling());
    };
    if let Some(number) = spelling.strip_prefix("@@rt:") {
        // The runtime's own atom: it binds the symbol by the atom's address.
        let name = format!("perry_runtime_symbol_atom_{number}");
        llmod.add_external_declaration(format!("@{name} = external global {ATOM_TY}"));
        return Some(name);
    }
    let image = match spelling.strip_prefix("@@wk:") {
        Some(number) => create_families::ImageKey::WellKnown(number.parse().ok()?),
        None => create_families::ImageKey::Registered(spelling.strip_prefix("@@for:")?.into()),
    };
    Some(symbol_atom(llmod, strings, emitted, module_prefix, &image).0)
}

/// A module and the prototype keys of its classes.
type ModulePrototypeKeys = (String, BTreeMap<u32, (String, String)>);

/// The static atom global of a symbol key of a carried prototype layout
/// (emitting it once per module) and its index hash: a well-known symbol
/// (`ATOM_KIND_WELL_KNOWN_SYMBOL`, its number) or a registered one
/// (`ATOM_KIND_REGISTERED_SYMBOL`, its registry key as an image string), or
/// a module-local one (`ATOM_KIND_BINDING_SYMBOL`, this module's own record:
/// the prototype's bind hands its symbol).
fn symbol_atom(
    llmod: &mut LlModule,
    strings: &mut StringPool,
    emitted: &mut BTreeMap<String, String>,
    module_prefix: &str,
    key: &create_families::ImageKey,
) -> (String, u64) {
    if let create_families::ImageKey::Local(binding) = key {
        let spelling = format!("@@local:{module_prefix}:{binding}");
        let hash = fnv1a(spelling.as_bytes());
        let spelling = format!("\u{1}{spelling}");
        if let Some(name) = emitted.get(&spelling) {
            return (name.clone(), hash);
        }
        let name = format!("perry_atom_local_{module_prefix}_{binding}");
        let sect = section(
            &llmod.target_triple,
            "perry_atoms",
            "__DATA,__perry_atoms",
            ".perryatm$m",
        );
        let atom_storage = atom_storage(&llmod.target_triple);
        llmod.add_raw_global(format!(
            "@{name} = internal {atom_storage} {ATOM_TY} {{ i64 {}, ptr null, i8 {}, [3 x i8] zeroinitializer, i32 0 }}, section \"{sect}\", align 8",
            hash as i64,
            crate::runtime_abi::ATOM_KIND_BINDING_SYMBOL,
        ));
        emitted.insert(spelling, name.clone());
        return (name, hash);
    }
    let (spelling, kind, image, index) = match key {
        create_families::ImageKey::WellKnown(i) => (
            format!("@@wk:{i}"),
            crate::runtime_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
            "null".to_string(),
            *i,
        ),
        create_families::ImageKey::Registered(desc) => {
            let idx = strings.intern(desc);
            let image = crate::codegen::string_pool_image_pointer(strings.entry(idx));
            (
                format!("@@for:{desc}"),
                crate::runtime_abi::ATOM_KIND_REGISTERED_SYMBOL,
                image,
                0,
            )
        }
        create_families::ImageKey::Str(k) => unreachable!("string key {k} is not a symbol atom"),
        create_families::ImageKey::Local(_) => unreachable!("handled above"),
    };
    let hash = fnv1a(spelling.as_bytes());
    // Not a string key's spelling: string atoms share `emitted`.
    let spelling = format!("\u{1}{spelling}");
    if let Some(name) = emitted.get(&spelling) {
        return (name.clone(), hash);
    }
    let hex: String = spelling.bytes().map(|b| format!("{b:02x}")).collect();
    let name = format!("perry_atom_sym_{hex}");
    let sect = section(
        &llmod.target_triple,
        "perry_atoms",
        "__DATA,__perry_atoms",
        ".perryatm$m",
    );
    let atom_storage = atom_storage(&llmod.target_triple);
    llmod.add_coalesced_global(&name, format!(
        "@{name} = weak_odr {atom_storage} {ATOM_TY} {{ i64 {}, ptr {image}, i8 {kind}, [3 x i8] zeroinitializer, i32 {index} }}, section \"{sect}\", align 8",
        hash as i64,
    ));
    emitted.insert(spelling, name.clone());
    (name, hash)
}

thread_local! {
    /// R-CLASS-PROTO-IMAGE: the module (by prefix) whose prototype key lists
    /// were emitted last, and per class id the key records global and the
    /// user address of its image list cell.
    static MODULE_PROTOTYPE_KEYS: RefCell<ModulePrototypeKeys> =
        const { RefCell::new((String::new(), BTreeMap::new())) };
}

/// R-CLASS-PROTO-IMAGE: the key records and image list cell of the prototype
/// of class `cid` this module (`module_prefix`) emitted, as the two pointer
/// constants of its class declaration (`ptr @records`, `ptr <cell>`).
pub(crate) fn prototype_key_list(module_prefix: &str, cid: u32) -> Option<(String, String)> {
    MODULE_PROTOTYPE_KEYS.with(|m| {
        let m = m.borrow();
        (m.0 == module_prefix)
            .then(|| m.1.get(&cid).cloned())
            .flatten()
    })
}

/// R-CLASS-PROTO-IMAGE: for each static prototype content of this module
/// (`static_shape_ids::module_static_prototypes`), its key records
/// (`constructor`, the string members, the known-symbol members; slot =
/// position, the content's attribute entries) and their canonical key list as
/// an image cell, the R-CLASS-KEYS-IMAGE form applied to the prototype. The
/// prototype's birth links the cell instead of growing the list key by key.
/// A content with a key that is no atom gets neither.
fn emit_prototype_key_lists(
    llmod: &mut LlModule,
    strings: &mut StringPool,
    atoms: &mut BTreeMap<String, String>,
    module_prefix: &str,
) {
    let triple = llmod.target_triple.clone();
    for (cid, shape) in crate::codegen::static_shape_ids::module_static_prototypes() {
        let names: Vec<&[u8]> = shape
            .keys
            .split(|b| *b == 0)
            .take(shape.key_count as usize)
            .collect();
        if names.len() != shape.key_count as usize
            || shape.attrs.len() != names.len()
            || names.first() != Some(&b"constructor".as_slice())
        {
            continue;
        }
        let mut keys = Vec::with_capacity(names.len());
        for (i, name) in names.iter().enumerate() {
            let Ok(name) = std::str::from_utf8(name) else {
                break;
            };
            let key = if let Some(symbol) = name.strip_prefix('\u{1}') {
                let image = if let Some(index) = symbol.strip_prefix("@@wk:") {
                    match index.parse() {
                        Ok(index) => create_families::ImageKey::WellKnown(index),
                        Err(_) => break,
                    }
                } else if let Some(desc) = symbol.strip_prefix("@@for:") {
                    create_families::ImageKey::Registered(desc.to_string())
                } else {
                    break;
                };
                symbol_atom(llmod, strings, atoms, module_prefix, &image)
            } else {
                match atom(llmod, strings, atoms, name) {
                    Some(atom) => (atom, fnv1a(name.as_bytes())),
                    None => break,
                }
            };
            keys.push((key.0, key.1, shape.attrs[i], i as u32));
        }
        if keys.len() != names.len() {
            continue;
        }
        let records = format!("perry_proto_keys_{cid}");
        let items: Vec<String> = keys
            .iter()
            .map(|(a, _, attrs, slot)| {
                format!(
                    "{KEY_TY} {{ ptr @{a}, i32 {slot}, i8 {}, i8 0, i16 {} }}",
                    *attrs as i8,
                    key_off(&triple, crate::target_layout::HeaderForm::Meta, *slot)
                )
            })
            .collect();
        // The records are defined before the list: on ELF the list is tied to
        // them (`realm_image::ArrayCell::owner`), and the class declaration
        // names both.
        llmod.add_raw_global(format!(
            "@{records} = internal constant [{} x {KEY_TY}] [{}], align 8",
            items.len(),
            items.join(", ")
        ));
        let cell = crate::codegen::realm_image::emit_layout_key_list(
            llmod,
            &format!("{records}_image_keys"),
            &keys,
            &records,
        );
        if cell == "null" {
            continue;
        }
        MODULE_PROTOTYPE_KEYS.with(|m| {
            m.borrow_mut().1.insert(cid, (format!("@{records}"), cell));
        });
    }
}

/// The head of an image descriptor.
#[derive(Clone, Copy)]
pub(crate) struct ImageDescriptorHead<'a> {
    pub(crate) family: u32,
    pub(crate) proto: &'a str,
    pub(crate) variant: u16,
    pub(crate) integrity: u8,
    pub(crate) coalesced: bool,
}

/// Emit a carried prototype layout's descriptor: its keys in order (slot =
/// position) with their attribute entries, its key index, and its
/// [[Prototype]] word.
fn emit_image_descriptor(
    llmod: &mut LlModule,
    sect: &str,
    desc_name: &str,
    keys: &[(String, u64, u8)],
    ImageDescriptorHead {
        family,
        proto,
        variant,
        integrity,
        coalesced,
    }: ImageDescriptorHead<'_>,
) {
    let count = keys.len();
    let triple = llmod.target_triple.clone();
    let tail = desc_tail(
        &triple,
        crate::target_layout::HeaderForm::Meta,
        count.max(1) as u32,
    );
    let cap = (count * 2).next_power_of_two().max(2);
    let mut index = vec![u32::MAX; cap];
    for (pos, (_, hash, _)) in keys.iter().enumerate() {
        let mut at = (*hash as usize) & (cap - 1);
        while index[at] != u32::MAX {
            at = (at + 1) & (cap - 1);
        }
        index[at] = pos as u32;
    }
    let key_items: Vec<String> = keys
        .iter()
        .enumerate()
        .map(|(i, (a, _, attrs))| {
            format!(
                "{KEY_TY} {{ ptr @{a}, i32 {i}, i8 {}, i8 0, i16 {} }}",
                *attrs as i8,
                key_off(&triple, crate::target_layout::HeaderForm::Meta, i as u32)
            )
        })
        .collect();
    let keys_name = format!("perry_layout_keys_{desc_name}");
    let index_name = format!("perry_layout_index_{desc_name}");
    // A coalesced descriptor is one definition per program: its name
    // is its content, so every module that emits it emits the same bytes,
    // and its key and index arrays coalesce with it under their own names.
    let keys_line = |linkage: &str| {
        format!(
            "@{keys_name} = {linkage} [{count} x {KEY_TY}] [{}], align 8",
            key_items.join(", ")
        )
    };
    let index_items: Vec<String> = index.iter().map(|v| format!("i32 {}", *v as i32)).collect();
    let index_line = |linkage: &str| {
        format!(
            "@{index_name} = {linkage} [{cap} x i32] [{}], align 4",
            index_items.join(", ")
        )
    };
    if coalesced {
        llmod.add_coalesced_global(&keys_name, keys_line("weak_odr constant"));
        llmod.add_coalesced_global(&index_name, index_line("weak_odr constant"));
    } else {
        llmod.add_raw_global(keys_line("private unnamed_addr constant"));
        llmod.add_raw_global(index_line("private unnamed_addr constant"));
    }
    let identity = 0;
    let word = crate::layout_ordinals::descriptor_word_in(
        // One program row for a coalesced descriptor, whichever module
        // reports it (`ProgramLayoutOrdinals::assign` merges equal keys).
        coalesced.then_some(""),
        desc_name,
        format!("{keys:?}|{family}|{proto}|{variant}|{integrity}"),
        if proto == "1" {
            2
        } else if proto == "0" {
            0
        } else {
            1
        },
        false,
        true,
        identity,
    );
    // The descriptor is defined before its key list: on ELF the list is
    // tied to it (`realm_image::ArrayCell::owner`).
    let mark = llmod.global_mark();
    let key_list = if coalesced {
        crate::codegen::realm_image::emit_coalesced_layout_key_list
    } else {
        crate::codegen::realm_image::emit_layout_key_list
    };
    let image_keys = key_list(
        llmod,
        &format!("{desc_name}_image_keys"),
        &keys
            .iter()
            .enumerate()
            .map(|(i, (a, h, attrs))| (a.clone(), *h, *attrs, i as u32))
            .collect::<Vec<_>>(),
        desc_name,
    );
    // R-BAND-COMPLETE: a prototype image is installed by the walk (no band
    // row); a module namespace draws its id at its first birth.
    if variant != crate::runtime_abi::LAYOUT_VARIANT_NAMESPACE {
        note_desc_band_row(
            &triple,
            DescNames {
                sect,
                desc_name,
                image_keys: &image_keys,
            },
            identity,
            true,
            None,
            Vec::new(),
            (0, 0, 0),
        );
    }
    let line = format!(
        "@{desc_name} = {}global {DESC_TY} {{ i32 {family}, i16 {variant}, i8 0, i8 {integrity}, i32 {}, i32 {}, i64 0, ptr inttoptr (i64 {proto} to ptr), ptr @{keys_name}, i32 {count}, i32 {}, ptr @{index_name}, i32 0, i32 0, ptr null, i32 {identity}, i32 0, ptr {image_keys}, {tail} }}, section \"{sect}\", align 8",
        if coalesced { "weak_odr " } else { "" },
        count.max(1),
        word.field(desc_name, DESC_LAYOUT_ID_OFFSET as u64) as i32,
        cap - 1
    );
    if coalesced {
        llmod.insert_coalesced_global(mark, desc_name, line);
    } else {
        llmod.insert_raw_global(mark, line);
    }
}

/// A bounded spelling fingerprint: length and its first six bytes. Full
/// byte equality resolves every collision; it is not a name's identity.
fn shadow_name_fingerprint(bytes: &[u8]) -> u64 {
    let mut key = (bytes.len() as u64) << 48;
    for (i, byte) in bytes.iter().take(6).enumerate() {
        key |= u64::from(*byte) << (8 * i);
    }
    key & !1
}

fn shadow_name_bucket(key: u64, mask: usize) -> usize {
    (((key ^ (key >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) as usize) & mask
}

/// The program's immutable shadow-name descriptor. Its spelling index and
/// admission masks are emitted by the entry module, never learned at run time.
/// Bit 0 of each fingerprint marks receiver names. Every target emits it: the
/// runtime's empty default is weak everywhere (wasm32 included), and without
/// this table no prototype slot store sets the shadow bit.
///
/// Exactly a permanent image has one: its bound
/// prototype-constant sites need the shadow bit once layout words exist, and
/// a staticlib entry defines the program's one strong descriptor.
pub(crate) fn emit_shadow_names(
    llmod: &mut LlModule,
    strings: &mut StringPool,
    permanent_image: bool,
) {
    if !permanent_image {
        return;
    }
    let mut names = crate::proto_constants::shadow_names();
    if names.is_empty() {
        return;
    }
    names.sort_by_key(|(name, _)| shadow_name_fingerprint(name.as_bytes()));
    let index_len = (2 * names.len()).next_power_of_two();
    let mut index = vec![u32::MAX; index_len];
    let mut masks = [[0u64; 64]; 2];
    let mut records = Vec::with_capacity(names.len());
    for (position, (name, receiver)) in names.iter().enumerate() {
        let bytes = name.as_bytes();
        let row = bytes.len() & 63;
        let prefix = (u64::from(bytes.first().copied().unwrap_or(0)) * 33)
            ^ u64::from(bytes.get(1).copied().unwrap_or(0));
        let bit = 1u64 << (prefix & 63);
        masks[1][row] |= bit;
        if *receiver {
            masks[0][row] |= bit;
        }
        let idx = strings.intern(name);
        let image = crate::codegen::string_pool_image_pointer(strings.entry(idx));
        let fingerprint = shadow_name_fingerprint(bytes);
        records.push(format!(
            "{ATOM_TY} {{ i64 {}, ptr {image}, i8 0, [3 x i8] zeroinitializer, i32 0 }}",
            (fingerprint | u64::from(*receiver)) as i64
        ));
        let mut bucket = shadow_name_bucket(fingerprint, index_len - 1);
        while index[bucket] != u32::MAX {
            bucket = (bucket + 1) & (index_len - 1);
        }
        index[bucket] = position as u32;
    }
    let count = names.len();
    llmod.add_raw_global(format!(
        "@perry_shadow_name_records = private constant [{count} x {ATOM_TY}] [{}], align 8",
        records.join(", ")
    ));
    let index_words = index
        .iter()
        .map(|w| format!("i32 {}", *w as i32))
        .collect::<Vec<_>>()
        .join(", ");
    llmod.add_raw_global(format!(
        "@perry_shadow_name_index = private constant [{index_len} x i32] [{index_words}], align 8"
    ));
    let masks = masks
        .iter()
        .flatten()
        .map(|w| format!("i64 {}", *w as i64))
        .collect::<Vec<_>>()
        .join(", ");
    llmod.add_raw_global(format!(
        "@perry_shadow_name_data = private constant {{ [128 x i64], ptr, ptr, i64 }} {{ [128 x i64] [{masks}], ptr @perry_shadow_name_index, ptr @perry_shadow_name_records, i64 {} }}, align 8", index_len - 1
    ));
    let sect = section(
        &llmod.target_triple,
        "perry_shadow_names",
        "__DATA,__perry_shnames",
        ".perryshn$m",
    );
    llmod.add_raw_global(format!(
        "@perry_shadow_name_descriptor = constant {ATOM_TY} {{ i64 {count}, ptr @perry_shadow_name_data, i8 0, [3 x i8] zeroinitializer, i32 0 }}, section \"{sect}\", align 8"
    ));
}

/// The static key list of a literal family, or `None` when it is not one.
fn literal_keys(props: &[(String, Expr)]) -> Option<Vec<String>> {
    let mut keys: Vec<String> = Vec::new();
    for (k, _) in props {
        if k == "__proto__" {
            return None;
        }
        if !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    (!keys.is_empty()).then_some(keys)
}

fn walk_expr<'a>(e: &'a Expr, out: &mut Vec<&'a [(String, Expr)]>) {
    match e {
        Expr::Object(props) => out.push(props),
        Expr::Closure { body, params, .. } => {
            for p in params {
                if let Some(d) = &p.default {
                    walk_expr(d, out);
                }
            }
            walk_stmts(body, out);
            return;
        }
        _ => {}
    }
    perry_hir::walker::walk_expr_children(e, &mut |c| walk_expr(c, out));
}

fn walk_stmts<'a>(body: &'a [Stmt], out: &mut Vec<&'a [(String, Expr)]>) {
    for s in body {
        match s {
            Stmt::Let { init: Some(e), .. }
            | Stmt::Expr(e)
            | Stmt::Throw(e)
            | Stmt::Return(Some(e), _) => walk_expr(e, out),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                walk_expr(condition, out);
                walk_stmts(then_branch, out);
                if let Some(b) = else_branch {
                    walk_stmts(b, out);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                walk_expr(condition, out);
                walk_stmts(body, out);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    walk_stmts(std::slice::from_ref(i.as_ref()), out);
                }
                if let Some(c) = condition {
                    walk_expr(c, out);
                }
                if let Some(u) = update {
                    walk_expr(u, out);
                }
                walk_stmts(body, out);
            }
            Stmt::Labeled { body, .. } => walk_stmts(std::slice::from_ref(body.as_ref()), out),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                walk_stmts(body, out);
                if let Some(c) = catch {
                    walk_stmts(&c.body, out);
                }
                if let Some(f) = finally {
                    walk_stmts(f, out);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                walk_expr(discriminant, out);
                for c in cases {
                    if let Some(t) = &c.test {
                        walk_expr(t, out);
                    }
                    walk_stmts(&c.body, out);
                }
            }
            _ => {}
        }
    }
}

/// Every static-key object literal of the module, in a deterministic order.
fn module_literals(hir: &HirModule) -> Vec<Vec<String>> {
    let mut lits: Vec<&[(String, Expr)]> = Vec::new();
    walk_stmts(&hir.init, &mut lits);
    for f in &hir.functions {
        walk_stmts(&f.body, &mut lits);
    }
    for c in &hir.classes {
        for f in c
            .constructor
            .iter()
            .chain(c.methods.iter())
            .chain(c.static_methods.iter())
        {
            walk_stmts(&f.body, &mut lits);
        }
        for (_, f) in c.getters.iter().chain(c.setters.iter()) {
            walk_stmts(&f.body, &mut lits);
        }
    }
    for g in &hir.globals {
        if let Some(e) = &g.init {
            walk_expr(e, &mut lits);
        }
    }
    let mut out: Vec<Vec<String>> = Vec::new();
    // Closed-shape literals lower to `new __AnonShape_<hash>()`: one family
    // per key sequence, its keys the synthesized class's fields in order.
    for c in &hir.classes {
        if c.name.starts_with("__AnonShape_") {
            let mut keys: Vec<String> = Vec::new();
            for f in &c.fields {
                if f.name == "__proto__" {
                    keys.clear();
                    break;
                }
                if !keys.contains(&f.name) {
                    keys.push(f.name.clone());
                }
            }
            if !keys.is_empty() {
                out.push(keys);
            }
        }
    }
    out.extend(lits.into_iter().filter_map(literal_keys));
    out
}

/// The program's colour `(bit, slot)` of `key` on this thread, as [`atom`]
/// emits it into the key's atom.
pub(crate) fn colour_of(key: &str) -> Option<(u32, u32)> {
    COLOURS.with(|c| c.borrow().get(key).copied())
}

/// Install the program's key colouring on this thread, which [`atom`] reads:
/// the static seed unit emits atoms outside any module's codegen.
pub(crate) fn set_colours(layouts: &ProgramLayouts) {
    COLOURS.with(|c| *c.borrow_mut() = layouts.colored.clone());
}

/// The descriptor prototype tag of a class family: 0 (the class's own
/// prototype) for every class but a declared-keys record, whose instances
/// have a null prototype (1, `require.cache`) or `%Object.prototype%` (3,
/// `exports`).
fn declared_proto_tag(class: &perry_hir::Class) -> u8 {
    if !class.is_declared_keys_record() {
        0
    } else if class.declared_keys_null_proto() {
        1
    } else {
        3
    }
}

/// The symbols of a descriptor.
#[derive(Clone, Copy)]
pub(crate) struct DescNames<'a> {
    pub(crate) sect: &'a str,
    pub(crate) desc_name: &'a str,
    pub(crate) image_keys: &'a str,
}

/// R-STATIC-BAND S3 (R-DESC-ROW): a descriptor the startup walk installs at
/// its section-position identity (the walked section, a carried word, no
/// static identity, a prototype link `perry_abi::section_proto_link`
/// accepts) whose key list is an image list of string atoms is a band row:
/// the births pre-pass reports its key tuples, the seed unit lays its list
/// out as band nodes.
///
/// S4.1 (R-BAND-COMPLETE): every other descriptor of the walked section
/// with a carried word and no static identity is one the walk installs
/// (symbol keys, a null or family prototype link, a prototype image): it is
/// reported as walked, and the band is not complete. The walk leaves the
/// rest unchanged: another section (literal first-birth families), an
/// uncarried word (word 0), a module namespace (never reported), and a
/// static identity (its seed publishes it before the walk). A carried
/// descriptor without a static identity takes its word from the plan, and
/// the plan holds only what this pre-pass reported, so no such descriptor
/// of the final code escapes the report.
fn note_desc_band_row(
    triple: &str,
    DescNames {
        sect,
        desc_name,
        image_keys,
    }: DescNames<'_>,
    identity: u32,
    carried: bool,
    proto: Option<(u64, bool)>,
    keys: Vec<(String, u64, u8, u32)>,
    record: (u32, u64, u32),
) {
    if identity != 0
        || !carried
        || sect
            != section(
                triple,
                "perry_layouts",
                "__DATA,__perry_layouts",
                ".perrylay$m",
            )
    {
        return;
    }
    let link = proto
        .and_then(|(tag, class_family)| perry_abi::section_proto_link(tag as usize, class_family));
    let row = link.is_some()
        && image_keys != "null"
        && !keys.is_empty()
        && keys.iter().all(|(atom, ..)| {
            atom.strip_prefix("perry_atom_").is_some_and(|hex| {
                !hex.is_empty() && hex.len() % 2 == 0 && hex.bytes().all(|b| b.is_ascii_hexdigit())
            })
        });
    crate::layout_ordinals::note_desc_band_row(crate::layout_ordinals::DescBandRow {
        symbol: desc_name.to_owned(),
        keys: if row { keys } else { Vec::new() },
        walked: !row,
        slot_count: record.0,
        rep: record.1,
        class_proto: if row && link == Some(perry_abi::SectionProtoLink::Class) {
            record.2
        } else {
            0
        },
    });
}

/// The class, methods and prototype of a descriptor.
#[derive(Clone, Copy)]
pub(crate) struct DescTail<'a> {
    pub(crate) slot_count: u32,
    pub(crate) class: (u32, u32),
    pub(crate) methods: &'a str,
    pub(crate) proto: u8,
}

/// One descriptor plus its keys and index tables. `keys` is the key sequence
/// in enumeration order with each key's slot.
fn emit_desc(
    llmod: &mut LlModule,
    sect: &str,
    names: (&str, &str, &str),
    family: u32,
    keys: &[(FamilyKey, String, u32)],
    DescTail {
        slot_count,
        class,
        methods,
        proto,
    }: DescTail<'_>,
) {
    let (keys_name, index_name, desc_name) = names;
    let count = keys.len();
    let triple = llmod.target_triple.clone();
    let tail = desc_tail(&triple, crate::target_layout::HeaderForm::Meta, slot_count);
    let cap = (count * 2).next_power_of_two().max(2);
    let mut index = vec![u32::MAX; cap];
    // The index answers property lookups (`perry-runtime`
    // `layout_desc::desc_position_hashed`): a private element is no property,
    // so it has no index entry.
    for (pos, (k, _, _)) in keys.iter().enumerate() {
        let Some(k) = k.name() else {
            continue;
        };
        let mut at = (fnv1a(k.as_bytes()) as usize) & (cap - 1);
        while index[at] != u32::MAX {
            at = (at + 1) & (cap - 1);
        }
        index[at] = pos as u32;
    }
    // Every key of a class family (case 2c) carries
    // `perry_abi::LAYOUT_KEY_OPTIONAL` (0x80): absent while its slot holds
    // the hole. A birth writes no key; a store adds it, and a private
    // element's claim fills it (`LAYOUT_KEY_PRIVATE_FIELD` too). A key its
    // constructor defines (`FamilyKey::Defined`) carries the definition's
    // attributes, which its definition alone fills the hole with.
    let key_items: Vec<String> = keys
        .iter()
        .map(|(k, a, slot)| {
            let attrs = crate::runtime_abi::LAYOUT_KEY_OPTIONAL
                | if k.is_private() {
                    crate::runtime_abi::LAYOUT_KEY_PRIVATE_FIELD
                } else {
                    k.attrs()
                };
            format!(
                "{KEY_TY} {{ ptr @{a}, i32 {slot}, i8 {}, i8 0, i16 {} }}",
                attrs as i8,
                key_off(&triple, crate::target_layout::HeaderForm::Meta, *slot)
            )
        })
        .collect();
    llmod.add_raw_global(format!(
        "@{keys_name} = private unnamed_addr constant [{count} x {KEY_TY}] [{}], align 8",
        key_items.join(", ")
    ));
    let index_items: Vec<String> = index.iter().map(|v| format!("i32 {}", *v as i32)).collect();
    llmod.add_raw_global(format!(
        "@{index_name} = private unnamed_addr constant [{cap} x i32] [{}], align 4",
        index_items.join(", ")
    ));
    let word = crate::layout_ordinals::descriptor_word(
        desc_name,
        format!("{keys:?}|{family}|{slot_count}|{class:?}"),
        // A family the descriptor links to null (`require.cache`) carries
        // the null identity, which only a null-kind word names.
        if proto == 1 { 2 } else { 0 },
        true,
        // Both nominal and admitted classless families carry their DPA word.
        true,
        0,
    );
    // The descriptor is defined before its key list: on ELF the list is
    // tied to it (`realm_image::ArrayCell::owner`).
    let mark = llmod.global_mark();
    let key_tuples = keys
        .iter()
        .map(|(key, atom, slot)| {
            let attrs = crate::runtime_abi::LAYOUT_KEY_OPTIONAL
                | if key.is_private() {
                    crate::runtime_abi::LAYOUT_KEY_PRIVATE_FIELD
                } else {
                    key.attrs()
                };
            (atom.clone(), fnv1a(key.spelling().as_bytes()), attrs, *slot)
        })
        .collect::<Vec<_>>();
    let image_keys = crate::codegen::realm_image::emit_layout_key_list(
        llmod,
        &format!("{desc_name}_image_keys"),
        &key_tuples,
        desc_name,
    );
    note_desc_band_row(
        &triple,
        DescNames {
            sect,
            desc_name,
            image_keys: &image_keys,
        },
        0,
        true,
        Some((proto as u64, class.0 != 0)),
        key_tuples,
        (slot_count, 0, class.0),
    );
    llmod.insert_raw_global(mark, format!(
        "@{desc_name} = global {DESC_TY} {{ i32 {family}, i16 0, i8 0, i8 0, i32 {slot_count}, i32 {}, i64 0, ptr inttoptr (i64 {} to ptr), ptr @{keys_name}, i32 {count}, i32 {}, ptr @{index_name}, i32 {}, i32 {}, ptr {methods}, i32 0, i32 {}, ptr {image_keys}, {tail} }}, section \"{sect}\", align 8",
        word.field(desc_name, DESC_LAYOUT_ID_OFFSET as u64) as i32,
        // The `PerryLayoutDesc.proto` tag (perry-runtime `layout_desc`).
        proto,
        cap - 1,
        class.0,
        class.1,
        // Every slot of a class family is `Any` (rep 0): a hole or a value.
        crate::runtime_abi::layout_gc_plan(slot_count, 0) as i32
    ));
}

/// What decides the layouts a module emits.
#[derive(Clone, Copy)]
pub(crate) struct ModuleLayoutInputs<'a> {
    pub(crate) permanent_image: bool,
    pub(crate) layouts: &'a ProgramLayouts,
    pub(crate) is_entry_module: bool,
    pub(crate) namespace: &'a [crate::NamespaceEntry],
    pub(crate) adopts_cjs_exports: bool,
}

type NamedVariant = (u64, Vec<(FamilyKey, String, u32)>, u32);

/// Emit the module's layout descriptors (a permanent image only: atoms point
/// at image strings). Returns how many.
pub(crate) fn emit_module_layouts(
    llmod: &mut LlModule,
    strings: &mut StringPool,
    hir: &HirModule,
    module_prefix: &str,
    ModuleLayoutInputs {
        permanent_image,
        layouts,
        is_entry_module,
        namespace,
        adopts_cjs_exports,
    }: ModuleLayoutInputs<'_>,
) -> usize {
    MODULE_PROTOTYPE_KEYS.with(|m| *m.borrow_mut() = (module_prefix.to_string(), BTreeMap::new()));
    if !permanent_image {
        return 0;
    }
    COLOURS.with(|c| *c.borrow_mut() = layouts.colored.clone());
    let mut atoms: BTreeMap<String, String> = BTreeMap::new();
    // Step 5 (case 2c): the entry module carries an atom for every coloured
    // key, so the runtime learns every colour from the atom section.
    if is_entry_module {
        for key in layouts.colored.keys() {
            let _ = atom(llmod, strings, &mut atoms, key);
            colour_record(llmod, strings, key);
        }
    }
    let sect = section(
        &llmod.target_triple,
        "perry_layouts",
        "__DATA,__perry_layouts",
        ".perrylay$m",
    );
    let mut n = 0usize;
    emit_prototype_key_lists(llmod, strings, &mut atoms, module_prefix);
    // Step 1: the carried family states first (generated code references
    // them by name), then every literal family as static data.
    let carried: Vec<FamilyLayout> = MODULE_FAMILIES.with(|m| m.borrow().layouts.clone());

    for (ordinal, fam) in carried.iter().enumerate() {
        let mut atom_names = Vec::with_capacity(fam.keys.len());
        for k in &fam.keys {
            atom_names.push(
                atom(llmod, strings, &mut atoms, k)
                    .expect("a family key is an atom (`key_is_atom`)"),
            );
        }
        let mut keys = fam.keys.clone();
        let first_hash = if fam.array_named {
            let name = "perry_atom_well_known_iterator";
            let atom_sect = section(
                &llmod.target_triple,
                "perry_atoms",
                "__DATA,__perry_atoms",
                ".perryatm$m",
            );
            let hash = crate::runtime_abi::well_known_symbol_atom_hash(
                crate::runtime_abi::WELL_KNOWN_SYMBOL_ITERATOR,
            );
            // weak_odr coalesces one well-known atom across modules.
            if !atoms.contains_key(name) {
                let atom_storage = atom_storage(&llmod.target_triple);
                llmod.add_coalesced_global(name, format!(
                    "@{name} = weak_odr {atom_storage} {ATOM_TY} {{ i64 {}, ptr null, i8 {}, [3 x i8] zeroinitializer, i32 {} }}, section \"{atom_sect}\", align 8",
                    hash as i64, crate::runtime_abi::ATOM_KIND_WELL_KNOWN_SYMBOL,
                    crate::runtime_abi::WELL_KNOWN_SYMBOL_ITERATOR));
                atoms.insert(name.into(), name.into());
            }
            keys.insert(0, String::new());
            atom_names.insert(0, name.into());
            Some(hash)
        } else {
            None
        };
        let family = (fnv1a(format!("{}#fam{ordinal}", hir.name).as_bytes()) as u32) & 0x7FFF_FFFF;
        emit_descriptor(
            llmod,
            &sect,
            &fam.desc_global,
            &format!("{}_fam", fam.desc_global),
            &keys,
            DescriptorParts {
                atom_names: &atom_names,
                family,
                slot_count: fam.slot_count + u32::from(fam.array_named),
                rep: fam.rep,
                layout_id: LAYOUT_ID_CARRIED,
                first_hash,
                proto: "0",
                array_named: fam.array_named,
            },
        );
        // The id word on its own, so a function loads it once at entry.
        llmod.add_raw_global(format!(
            "@{} = internal alias i32, getelementptr (i8, ptr @{}, i64 {DESC_LAYOUT_ID_OFFSET})",
            layout_id_global(&fam.desc_global),
            fam.desc_global
        ));
        n += 1;
    }
    // Step 1: `Object.create(P)` families (`create_families`): each
    // prototype binding's identity record, then each creation point's
    // carried layout naming it.
    let (protos, create_sites, images) = create_families::emission();
    for global in &protos {
        llmod.add_raw_global(format!(
            "@{global} = internal global {{ i64, ptr }} {{ i64 0, ptr null }}, align 8"
        ));
    }
    // Object model §3.6: each prototype's carried layout (its birth when
    // the object its initializer built is exactly this).
    for image in &images {
        let mut keys = Vec::with_capacity(image.entries.len());
        for e in &image.entries {
            let (name, hash) = match &e.key {
                create_families::ImageKey::Str(k) => (
                    atom(llmod, strings, &mut atoms, k)
                        .expect("an image key is an atom (`create_families::layout_key`)"),
                    fnv1a(k.as_bytes()),
                ),
                key => symbol_atom(llmod, strings, &mut atoms, module_prefix, key),
            };
            keys.push((name, hash, e.attrs));
        }
        let family = (fnv1a(image.desc_global.as_bytes()) as u32) & 0x7FFF_FFFF;
        let proto = match &image.proto {
            None => "0".to_string(),
            Some(None) => "1".to_string(),
            Some(Some(fam)) => format!("ptrtoint (ptr @{fam} to i64)"),
        };
        emit_image_descriptor(
            llmod,
            &sect,
            &image.desc_global,
            &keys,
            ImageDescriptorHead {
                family,
                proto: &proto,
                variant: crate::runtime_abi::LAYOUT_VARIANT_PROTOTYPE_IMAGE,
                integrity: 0,
                coalesced: false,
            },
        );
        llmod.add_raw_global(format!(
            "@{} = internal alias i32, getelementptr (i8, ptr @{}, i64 {DESC_LAYOUT_ID_OFFSET})",
            layout_id_global(&image.desc_global),
            image.desc_global
        ));
        n += 1;
    }
    for site in &create_sites {
        let atom_names: Vec<String> = site
            .keys
            .iter()
            .map(|k| {
                atom(llmod, strings, &mut atoms, k)
                    .expect("a create-family key is an atom (`create_families::layout_key`)")
            })
            .collect();
        let family = (fnv1a(site.desc_global.as_bytes()) as u32) & 0x7FFF_FFFF;
        emit_descriptor(
            llmod,
            &sect,
            &site.desc_global,
            &format!("{}_fam", site.desc_global),
            &site.keys,
            DescriptorParts {
                atom_names: &atom_names,
                family,
                slot_count: site.slots.max(1),
                rep: 0,
                layout_id: LAYOUT_ID_CARRIED,
                first_hash: None,
                proto: &format!("ptrtoint (ptr @{} to i64)", site.proto_global),
                array_named: false,
            },
        );
        llmod.add_raw_global(format!(
            "@{} = internal alias i32, getelementptr (i8, ptr @{}, i64 {DESC_LAYOUT_ID_OFFSET})",
            layout_id_global(&site.desc_global),
            site.desc_global
        ));
        n += 1;
    }
    // A module literal's own key list registers its atoms (other descriptors
    // and the seed name them), but gets no descriptor: its layout id would be
    // 0, which the startup walk skips (`walk_skips_row`), so the descriptor
    // would be unused data and a static row.
    for keys in module_literals(hir) {
        for k in &keys {
            if atom(llmod, strings, &mut atoms, k).is_none() {
                break;
            }
        }
    }
    // Completed literal facts were emitted by the compiler and installed by
    // the static seed before descriptor registration. This descriptor names
    // that same shape, including its ConstFn slots; allocation never matches
    // values or discovers a different shape.
    for (shape, id) in crate::codegen::static_constfn::literal_seed_descriptors() {
        if shape.proto != crate::codegen::BirthProto::Literal {
            continue;
        }
        let keys: Vec<String> = shape
            .keys
            .split(|&b| b == 0)
            .take(shape.key_count as usize)
            .map(|k| String::from_utf8(k.to_vec()).expect("literal key UTF-8"))
            .collect();
        let atom_names: Vec<_> = keys
            .iter()
            .map(|key| atom(llmod, strings, &mut atoms, key).expect("static literal atom"))
            .collect();
        let name = literal_desc_symbol(module_prefix, id);
        let family = (fnv1a(name.as_bytes()) as u32) & 0x7FFF_FFFF;
        emit_descriptor(
            llmod,
            &sect,
            &name,
            &name,
            &keys,
            DescriptorParts {
                atom_names: &atom_names,
                family,
                slot_count: shape.live,
                rep: shape.rep,
                layout_id: id,
                first_hash: None,
                proto: "0",
                array_named: false,
            },
        );
        n += 1;
    }
    // Case 2c: the family descriptors this module allocates from but another
    // module defines.
    let owned_families: std::collections::BTreeSet<u32> = hir
        .classes
        .iter()
        .filter(|c| layouts.families.contains_key(&c.id) && layouts.owns_family(c.id, &hir.name))
        .map(|c| c.id)
        .collect();
    let mut external_declarations: std::collections::BTreeSet<String> =
        std::collections::BTreeSet::new();
    for (cid, variant) in FAMILY_DESC_USES.with(|u| std::mem::take(&mut *u.borrow_mut())) {
        if !owned_families.contains(&cid) {
            let suffix = variant.map(|v| format!("_v{v}")).unwrap_or_default();
            external_declarations.insert(format!(
                "@perry_layout_class_{cid}{suffix} = external global {DESC_TY}"
            ));
        }
    }
    // A copy of a class another module owns still registers its declaration
    // (`codegen::class_declarations`), which names the owner's symbols.
    for c in &hir.classes {
        let Some(fam) = layouts.families.get(&c.id) else {
            continue;
        };
        if owned_families.contains(&c.id) {
            continue;
        }
        external_declarations.insert(format!(
            "@perry_layout_class_{} = external global {DESC_TY}",
            c.id
        ));
        if !fam.variants.is_empty() {
            external_declarations.insert(format!(
                "@perry_family_variants_{} = external constant {{ i32, i32, [0 x {{ i64, ptr }}] }}",
                c.id
            ));
        }
    }
    for decl in external_declarations {
        llmod.add_raw_global(decl);
    }
    // Case 2c: one descriptor per static class family defined here, with the
    // slots `layout_families::assign_slots` gave its keys.
    'class: for class in &hir.classes {
        let Some(fam): Option<&ClassFamilyLayout> = layouts.families.get(&class.id) else {
            continue;
        };
        if !owned_families.contains(&class.id) {
            continue;
        }
        let mut named = Vec::with_capacity(fam.keys.len());
        for (k, slot) in &fam.keys {
            match family_atom(llmod, strings, &mut atoms, module_prefix, k) {
                Some(a) => named.push((k.clone(), a, *slot)),
                None => continue 'class,
            }
        }
        // Sabotage for the slot witness (`perry_family_slot_verify`): the
        // descriptor disagrees with the slots compiled code uses.
        if named.len() >= 2 && std::env::var("PERRY_FAMILY_SLOT_SABOTAGE").as_deref() == Ok("1") {
            let s0 = named[0].2;
            named[0].2 = named[1].2;
            named[1].2 = s0;
        }
        let family =
            (fnv1a(format!("{}#class#{}", hir.name, class.name).as_bytes()) as u32) & 0x7FFF_FFFF;
        // The creation split's layouts first (all or none: the table names
        // every one).
        let mut variants: Vec<NamedVariant> = Vec::new();
        for v in &fam.variants {
            let mut vnamed = Vec::with_capacity(v.keys.len());
            for (k, slot) in &v.keys {
                match family_atom(llmod, strings, &mut atoms, module_prefix, k) {
                    Some(a) => vnamed.push((k.clone(), a, *slot)),
                    None => break,
                }
            }
            if vnamed.len() != v.keys.len() {
                variants.clear();
                break;
            }
            variants.push((v.key_bits, vnamed, v.slot_count));
        }
        let methods = methods::emit(llmod, strings, &mut atoms, fam);
        let literal = layouts.literal_families.contains(&fam.class_id);
        let identity = if literal {
            (0, 0)
        } else {
            (fam.class_id, fam.parent_class_id)
        };
        // First-birth literal descriptors are static image data outside the
        // startup enumeration. DPA assigns their immutable row words; the
        // runtime publishes the current agent's facts only at first birth.
        let family_section = if literal {
            section(
                &llmod.target_triple,
                "perry_literal_layouts",
                "__DATA,__perry_litlay",
                ".perrylit$m",
            )
        } else {
            sect.clone()
        };
        emit_desc(
            llmod,
            &family_section,
            (
                &format!("perry_layout_keys_{module_prefix}_{n}"),
                &format!("perry_layout_index_{module_prefix}_{n}"),
                &format!("perry_layout_class_{}", fam.class_id),
            ),
            family,
            &named,
            DescTail {
                slot_count: fam.slot_count,
                class: identity,
                methods: &methods,
                proto: declared_proto_tag(class),
            },
        );
        n += 1;
        let mut entries = Vec::with_capacity(variants.len());
        for (j, (key_bits, vnamed, slot_count)) in variants.iter().enumerate() {
            let name = format!("perry_layout_class_{}_v{j}", fam.class_id);
            emit_desc(
                llmod,
                &family_section,
                (
                    &format!("perry_layout_keys_{module_prefix}_{n}"),
                    &format!("perry_layout_index_{module_prefix}_{n}"),
                    &name,
                ),
                family,
                vnamed,
                DescTail {
                    slot_count: *slot_count,
                    class: identity,
                    methods: &methods,
                    proto: declared_proto_tag(class),
                },
            );
            n += 1;
            entries.push((*key_bits, name));
        }
        // `perry-runtime` `layout_desc::PerryFamilyVariants`: the argument
        // index, the count, then (constant bits, descriptor) sorted by the
        // constant's bits.
        if !entries.is_empty() {
            entries.sort();
            let items: Vec<String> = entries
                .iter()
                .map(|(k, name)| format!("{{ i64, ptr }} {{ i64 {}, ptr @{name} }}", *k as i64))
                .collect();
            llmod.add_raw_global(format!(
                "@perry_family_variants_{} = constant {{ i32, i32, [{} x {{ i64, ptr }}] }} {{ i32 {}, i32 {}, [{} x {{ i64, ptr }}] [{}] }}, align 8",
                fam.class_id,
                entries.len(),
                fam.discriminant,
                entries.len(),
                entries.len(),
                items.join(", ")
            ));
        }
    }
    // The module's namespace object (ECMA-262 10.4.6): one carried layout,
    // born complete (`js_create_namespace_layout`).
    if let Some(ns_keys) = namespace_layout(namespace, permanent_image, adopts_cjs_exports) {
        let mut keys: Vec<(String, u64, u8)> = ns_keys
            .iter()
            .map(|(k, attrs)| {
                let name = atom(llmod, strings, &mut atoms, k)
                    .expect("a namespace layout key is an atom (`namespace_layout`)");
                (name, fnv1a(k.as_bytes()), *attrs)
            })
            .collect();
        // 10.4.6: `@@toStringTag` is an own non-writable, non-enumerable,
        // non-configurable data property holding "Module", after the names.
        let (tag, tag_hash) = symbol_atom(
            llmod,
            strings,
            &mut atoms,
            module_prefix,
            &create_families::ImageKey::WellKnown(NAMESPACE_TAG_SYMBOL),
        );
        keys.push((tag, tag_hash, NAMESPACE_TAG_ATTRS));
        let desc = namespace_desc_symbol(&ns_keys);
        let family = (fnv1a(desc.as_bytes()) as u32) & 0x7FFF_FFFF;
        emit_image_descriptor(
            llmod,
            &sect,
            &desc,
            &keys,
            ImageDescriptorHead {
                family,
                proto: "1",
                variant: crate::runtime_abi::LAYOUT_VARIANT_NAMESPACE,
                integrity: crate::runtime_abi::LAYOUT_INTEGRITY_NON_EXTENSIBLE,
                coalesced: true,
            },
        );
        n += 1;
    }
    // Append missing seeded atoms after existing layout atoms. This retains
    // the startup ordering of unrelated keys while covering spilled contents.
    for key in crate::codegen::static_shape_ids::module_seed_keys() {
        atom(llmod, strings, &mut atoms, &key);
    }

    function_families::emit(llmod, strings, &mut atoms);
    n
}

/// The well-known symbol number of `Symbol.toStringTag`.
const NAMESPACE_TAG_SYMBOL: u32 = 4;
const _: () =
    assert!(crate::runtime_abi::WELL_KNOWN_SYMBOLS[NAMESPACE_TAG_SYMBOL as usize].len() == 11);
/// A namespace's `@@toStringTag` attributes: non-writable, non-enumerable,
/// non-configurable data.
const NAMESPACE_TAG_ATTRS: u8 = crate::runtime_abi::LAYOUT_KEY_NON_WRITABLE
    | crate::runtime_abi::LAYOUT_KEY_NON_ENUMERABLE
    | crate::runtime_abi::LAYOUT_KEY_NON_CONFIGURABLE;
/// The value of a namespace's `@@toStringTag` (ECMA-262 10.4.6).
pub(crate) const NAMESPACE_TAG: &str = "Module";

/// The descriptor of a namespace layout ([`namespace_layout`]), named by a
/// digest of its content: its (name, attributes) list. The rest of the
/// descriptor (`@@toStringTag`, null [[Prototype]], non-extensible) is the
/// same for every namespace, so modules whose namespaces have equal lists
/// share one descriptor, one row and one shape; each module still builds its
/// own namespace object (`js_create_namespace_layout`) with its own values.
pub(crate) fn namespace_desc_symbol(keys: &[(String, u8)]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for (name, attrs) in keys {
        h.update((name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
        h.update([*attrs]);
    }
    let hash: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    format!("perry_layout_ns_{}_{hash}", keys.len())
}

/// Whether namespace entry `entry` is a live binding: its key is an accessor
/// whose getter reads the binding at access time. A variable's value can
/// change after the namespace is built (and may be in its TDZ), and an
/// `export * as X` names a namespace that may be built only after this one:
/// this module's own (#10160), or another module's in an import cycle
/// (#11826). A class function takes its parent when it is made, so a
/// namespace built before the class is defined must not make it.
pub(crate) fn namespace_entry_is_live(entry: &crate::NamespaceEntry) -> bool {
    matches!(
        &entry.kind,
        crate::NamespaceEntryKind::LocalVar { .. }
            | crate::NamespaceEntryKind::ForeignVar { .. }
            | crate::NamespaceEntryKind::NestedNamespace { .. }
            | crate::NamespaceEntryKind::LiveClass { .. }
    )
}

/// A module namespace object's compiler-owned layout (ECMA-262 10.4.6): its
/// export names in entry order (the driver sorts them; slot = position),
/// each with its attribute entry, followed in the descriptor by
/// `@@toStringTag` ([`NAMESPACE_TAG`]). A live binding is a non-configurable
/// enumerable accessor with a getter, every other export a writable,
/// enumerable, non-configurable data property. The descriptor also says
/// `null` [[Prototype]] and non-extensible.
///
/// `None` when this compile emits no layouts, a name repeats, or a name is
/// no atom: then the namespace is built key by key. The populator and the
/// descriptor emitter both ask this one function.
pub(crate) fn namespace_layout(
    entries: &[crate::NamespaceEntry],
    permanent_image: bool,
    adopts_cjs_exports: bool,
) -> Option<Vec<(String, u8)>> {
    use crate::runtime_abi::{
        LAYOUT_KEY_ACCESSOR, LAYOUT_KEY_HAS_GET, LAYOUT_KEY_NON_CONFIGURABLE,
        LAYOUT_KEY_NON_WRITABLE,
    };
    // A CommonJS namespace under Bun interop takes its run-time
    // `module.exports` keys after birth (`js_create_cjs_namespace`): its key
    // set is not fixed, so it has no layout.
    if adopts_cjs_exports || !permanent_image {
        return None;
    }
    let mut seen = std::collections::HashSet::with_capacity(entries.len());
    let mut keys = Vec::with_capacity(entries.len());
    for entry in entries {
        if !key_is_atom(&entry.name) || !seen.insert(entry.name.as_str()) {
            return None;
        }
        let attrs = if namespace_entry_is_live(entry) {
            LAYOUT_KEY_ACCESSOR
                | LAYOUT_KEY_HAS_GET
                | LAYOUT_KEY_NON_WRITABLE
                | LAYOUT_KEY_NON_CONFIGURABLE
        } else {
            LAYOUT_KEY_NON_CONFIGURABLE
        };
        keys.push((entry.name.clone(), attrs));
    }
    Some(keys)
}

/// Descriptor of a compiler-declared completed literal shape.
pub(crate) fn literal_desc_symbol(prefix: &str, id: u32) -> String {
    format!("perry_layout_literal_{prefix}_{id}")
}

/// The fields of a descriptor.
#[derive(Clone, Copy)]
pub(crate) struct DescriptorParts<'a> {
    pub(crate) atom_names: &'a [String],
    pub(crate) family: u32,
    pub(crate) slot_count: u32,
    pub(crate) rep: u64,
    pub(crate) layout_id: u32,
    pub(crate) first_hash: Option<u64>,
    pub(crate) proto: &'a str,
    pub(crate) array_named: bool,
}

/// Emit one descriptor (its key sequence, slot = position, and key index).
fn emit_descriptor(
    llmod: &mut LlModule,
    sect: &str,
    desc_name: &str,
    suffix: &str,
    keys: &[String],
    DescriptorParts {
        atom_names,
        family,
        slot_count,
        rep,
        layout_id,
        first_hash,
        proto,
        array_named,
    }: DescriptorParts<'_>,
) {
    {
        let count = keys.len();
        let triple = llmod.target_triple.clone();
        let tail = desc_tail(&triple, crate::target_layout::HeaderForm::Meta, slot_count);
        let cap = (count * 2).next_power_of_two().max(2);
        let mut index = vec![u32::MAX; cap];
        for (pos, k) in keys.iter().enumerate() {
            let hash = if pos == 0 {
                first_hash.unwrap_or_else(|| fnv1a(k.as_bytes()))
            } else {
                fnv1a(k.as_bytes())
            };
            let mut at = (hash as usize) & (cap - 1);
            while index[at] != u32::MAX {
                at = (at + 1) & (cap - 1);
            }
            index[at] = pos as u32;
        }
        let keys_name = format!("perry_layout_keys_{suffix}");
        let index_name = format!("perry_layout_index_{suffix}");
        // An array's named layout (`array_families`) lists the keys its
        // store sites declare ahead of their first store, every slot born
        // holding the hole: each such key carries
        // `perry_abi::LAYOUT_KEY_OPTIONAL`, absent while its slot holds the
        // hole, as a class family's late key does. Position 0 is the
        // iterator key the runtime's `ARRAY_NAMED` layout leads with, which
        // keeps its runtime attributes. A literal family's birth writes every
        // key, so its keys carry none.
        let attrs_at = |i: usize| -> u8 {
            if array_named && i >= 1 {
                crate::runtime_abi::LAYOUT_KEY_OPTIONAL
            } else {
                0
            }
        };
        let key_items: Vec<String> = atom_names
            .iter()
            .enumerate()
            .map(|(i, a)| {
                format!(
                    "{KEY_TY} {{ ptr @{a}, i32 {i}, i8 {}, i8 0, i16 {} }}",
                    attrs_at(i) as i8,
                    key_off(&triple, crate::target_layout::HeaderForm::Meta, i as u32)
                )
            })
            .collect();
        llmod.add_raw_global(format!(
            "@{keys_name} = private unnamed_addr constant [{count} x {KEY_TY}] [{}], align 8",
            key_items.join(", ")
        ));
        let index_items: Vec<String> = index.iter().map(|v| format!("i32 {}", *v as i32)).collect();
        llmod.add_raw_global(format!(
            "@{index_name} = private unnamed_addr constant [{cap} x i32] [{}], align 4",
            index_items.join(", ")
        ));
        let identity = if layout_id == LAYOUT_ID_CARRIED {
            0
        } else {
            layout_id
        };
        let word = crate::layout_ordinals::descriptor_word(
            desc_name,
            format!("{keys:?}|{family}|{slot_count}|{rep}|{first_hash:?}|{proto}"),
            if proto == "1" {
                2
            } else if proto == "0" {
                0
            } else {
                1
            },
            false,
            layout_id != 0,
            identity,
        );
        // The descriptor is defined before its key list: on ELF the list is
        // tied to it (`realm_image::ArrayCell::owner`).
        let mark = llmod.global_mark();
        let key_tuples = atom_names
            .iter()
            .zip(keys)
            .enumerate()
            .map(|(i, (atom, key))| (atom.clone(), fnv1a(key.as_bytes()), attrs_at(i), i as u32))
            .collect::<Vec<_>>();
        let image_keys = crate::codegen::realm_image::emit_layout_key_list(
            llmod,
            &format!("{desc_name}_image_keys"),
            &key_tuples,
            desc_name,
        );
        note_desc_band_row(
            &triple,
            DescNames {
                sect,
                desc_name,
                image_keys: &image_keys,
            },
            identity,
            layout_id != 0,
            proto.parse::<u64>().ok().map(|tag| (tag, false)),
            key_tuples,
            (slot_count, rep, 0),
        );
        llmod.insert_raw_global(mark, format!(
            "@{desc_name} = global {DESC_TY} {{ i32 {family}, i16 0, i8 0, i8 0, i32 {slot_count}, i32 {}, i64 {}, ptr inttoptr (i64 {proto} to ptr), ptr @{keys_name}, i32 {count}, i32 {}, ptr @{index_name}, i32 0, i32 0, ptr null, i32 {identity}, i32 {}, ptr {image_keys}, {tail} }}, section \"{sect}\", align 8",
            word.field(desc_name, DESC_LAYOUT_ID_OFFSET as u64) as i32,
            rep as i64,
            cap - 1,
            crate::runtime_abi::layout_gc_plan(slot_count, rep) as i32
        ));
    }
}

#[cfg(test)]
mod comdat_tests;
#[cfg(test)]
mod function_run_facts_tests;
#[cfg(test)]
mod gc_plan_tests;

impl FamilyAdd {
    /// The header form predicted for the family's objects: the base of its
    /// slots.
    pub(crate) fn form(&self) -> crate::target_layout::HeaderForm {
        crate::target_layout::HeaderForm::Meta
    }
}

#[derive(Clone)]
pub(crate) struct CallableState {
    module_families: ModuleFamilies,
    colours: crate::layout_families::Colours,
}
pub(crate) fn callable_state() -> CallableState {
    CallableState {
        module_families: MODULE_FAMILIES.with(|s| s.borrow().clone()),
        colours: COLOURS.with(|s| s.borrow().clone()),
    }
}
impl CallableState {
    pub(crate) fn install(&self) {
        MODULE_FAMILIES.with(|s| *s.borrow_mut() = self.module_families.clone());
        COLOURS.with(|s| *s.borrow_mut() = self.colours.clone());
        FAMILY_DESC_USES.with(|s| s.borrow_mut().clear());
    }
}
pub(crate) struct CallableEffects {
    numeric_reads: std::collections::HashSet<usize>,
    family_desc_uses: std::collections::BTreeSet<(u32, Option<usize>)>,
}
pub(crate) fn take_callable_effects() -> CallableEffects {
    CallableEffects {
        numeric_reads: MODULE_FAMILIES.with(|s| std::mem::take(&mut s.borrow_mut().numeric_reads)),
        family_desc_uses: FAMILY_DESC_USES.with(|s| std::mem::take(&mut *s.borrow_mut())),
    }
}
impl CallableEffects {
    pub(crate) fn merge(self) {
        MODULE_FAMILIES.with(|s| s.borrow_mut().numeric_reads.extend(self.numeric_reads));
        FAMILY_DESC_USES.with(|s| s.borrow_mut().extend(self.family_desc_uses));
    }
}
