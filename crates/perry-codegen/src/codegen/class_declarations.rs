//! Each class's ClassBody instance members as ONE constant in the image
//! (`perry-runtime`'s `object::class_registry::declarations`): method bodies
//! and closure-convention entries, accessor halves, names and source order.
//! Module init registers the constant's address once per class
//! (`js_register_class_declaration`); the runtime keeps no per-member table.
//!
//! A computed member (`[k]() {}`) is listed in source order without a name;
//! its class definition names it when it evaluates the key
//! (`js_register_class_computed_method` / `_accessor`, keyed by the member's
//! source-order token, its function id). A member keyed by a symbol the
//! compiler knows (`[Symbol.iterator]`, `[Symbol.for("k")]`) of a class that
//! is not evaluated per expression is named here instead, by the symbol
//! (`FLAG_NAME_SYMBOL`), and its definition registers nothing.

use crate::strings::StringPool;

use perry_hir::expected_argument_count;

/// The LLVM type of one runtime `ClassMemberDecl`.
const MEMBER_TYPE: &str = "{ ptr, ptr, ptr, i32, i32, i32, i8, i8, i16 }";
const KIND_METHOD: u8 = 0;
const KIND_GETTER: u8 = 1;
const KIND_SETTER: u8 = 2;
const FLAG_SYNTHETIC_ARGUMENTS: u8 = 1;
const FLAG_REST: u8 = 2;
const FLAG_NAME_UTF8: u8 = perry_abi::layouts::CLASS_MEMBER_NAME_UTF8;
const FLAG_NAME_SYMBOL: u8 = perry_abi::layouts::CLASS_MEMBER_NAME_SYMBOL;
const FLAG_AT_HOME: u8 = perry_abi::layouts::CLASS_MEMBER_AT_HOME;
const FLAG_READS_CAPTURES: u8 = perry_abi::layouts::CLASS_MEMBER_READS_CAPTURES;
/// Runtime `CLASS_DECL_RECORD`: the declaration is the class's static record
/// (R-CLASS-RECORD-STATIC). Its class id counts as registered, its `length`
/// field is the class `.length`, a named method's definition order is its
/// string member order and its `set_length` slot its spec `.length`; module
/// init emits none of those registrations (`string_pool`).
const DECL_RECORD: u32 = 64;

/// The class `.length`: its constructor's. The one formula for the record and
/// for a registration.
pub(crate) fn class_spec_length(class: &perry_hir::Class) -> u32 {
    class
        .constructor
        .as_ref()
        .map_or(0, |ctor| expected_argument_count(&ctor.params))
}

/// The record slot of a method's spec `.length`, when it fits (`i16`); a
/// method whose length does not fit keeps its registration.
pub(crate) fn record_method_length(length: u32) -> Option<i16> {
    i16::try_from(length).ok()
}

/// One class's declaration constant: the global definitions to add to the
/// module and the symbol to register for `cid`.
pub(super) struct ClassDeclarationGlobal {
    pub(super) cid: u32,
    pub(super) symbol: String,
    pub(super) globals: [String; 2],
    /// The `.length` the record carries.
    pub(super) length: u32,
}

struct Member {
    order: u32,
    /// `ptr @bytes` or `ptr null`.
    name: String,
    /// [`FLAG_NAME_UTF8`] when the name bytes are valid UTF-8 (no lone
    /// surrogate), else 0.
    name_flag: u8,
    name_len: usize,
    code: String,
    entry: String,
    param_count: usize,
    kind: u8,
    flags: u8,
    set_length: i32,
}

/// The symbol spelling a computed instance member of class `cid` is declared
/// under: its key is a symbol the compiler knows and the class is not
/// evaluated per expression (`fresh`: those name their members per
/// evaluation).
pub(crate) fn declared_symbol_member<'a>(
    member: &'a perry_hir::ClassComputedMember,
    cid: u32,
    fresh: &std::collections::HashSet<u32>,
) -> Option<std::borrow::Cow<'a, str>> {
    if member.is_static || fresh.contains(&cid) {
        return None;
    }
    member.known_symbol()
}

/// The layouts and instance cells of the declared classes.
pub(crate) struct DeclaredCells<'a> {
    pub(crate) layouts: &'a crate::layout_families::ProgramLayouts,
    pub(crate) fresh: &'a std::collections::HashSet<u32>,
    /// R-CLASS-KEY-CELL: per local class id, the seed list cell its keys
    /// global holds, that global's field count and the birth rep.
    pub(crate) instance_cells: &'a std::collections::HashMap<u32, (String, u32, u64)>,
}

/// The declaration constants of `local_classes` (classes this module
/// defines, keyed by their ClassId). `info_ref` names (and requests) the
/// `JsFunctionInfo` global of a body. A class with no instance member and no
/// birth shape still gets its semantic role descriptor.
pub(super) fn class_declaration_globals(
    hir_module: &perry_hir::Module,
    local_classes: &[(u32, &perry_hir::Class)],
    strings: &StringPool,
    module_prefix: &str,
    info_ref: &mut dyn FnMut(&str) -> String,
    DeclaredCells {
        layouts,
        fresh,
        instance_cells,
    }: DeclaredCells<'_>,
) -> Vec<ClassDeclarationGlobal> {
    let mut out = Vec::new();
    for &(cid, class) in local_classes {
        let method_symbol =
            |name: &str| crate::symbol_names::method(module_prefix, &class.name, name);
        let named = |name: &str| {
            strings.lookup(name).map(|e| {
                let utf8 = std::str::from_utf8(&e.bytes).is_ok();
                (
                    format!("ptr @{}", e.bytes_global),
                    e.byte_len,
                    if utf8 { FLAG_NAME_UTF8 } else { 0 },
                )
            })
        };
        let mut members: Vec<Member> = Vec::new();
        let reads_captures = |body: &perry_hir::Function| {
            if super::string_pool::method_entries::reads_instance_captures(body) {
                FLAG_READS_CAPTURES
            } else {
                0
            }
        };
        let at_home = |half: &perry_hir::Function| {
            if fresh.contains(&cid) && super::string_pool::method_entries::reads_home(half) {
                FLAG_AT_HOME | reads_captures(half)
            } else {
                0
            }
        };
        for method in &class.methods {
            let Some((name, name_len, name_flag)) = named(&method.name) else {
                continue;
            };
            let code = method_symbol(&method.name);
            let synthetic = method
                .params
                .last()
                .is_some_and(|p| p.arguments_object.is_some());
            // A method reading `arguments` after `...rest` has two trailing
            // array parameters; the user rest is any rest that is not the
            // synthesized `arguments` slot.
            let rest = method
                .params
                .iter()
                .any(|p| p.is_rest && p.arguments_object.is_none());
            members.push(Member {
                order: method.id,
                name,
                name_len,
                name_flag,
                entry: format!("ptr {}", info_ref(&format!("{code}__eclo"))),
                code: format!("ptr @{code}"),
                param_count: method.params.len(),
                kind: KIND_METHOD,
                flags: if synthetic {
                    FLAG_SYNTHETIC_ARGUMENTS
                } else {
                    0
                } | if rest { FLAG_REST } else { 0 }
                    | reads_captures(method),
                set_length: record_method_length(expected_argument_count(&method.params))
                    .map_or(-1, i32::from),
            });
        }
        for (prop, getter) in &class.getters {
            if class.static_accessor_fn_ids.contains(&getter.id) {
                continue;
            }
            let Some((name, name_len, name_flag)) = named(prop) else {
                continue;
            };
            members.push(Member {
                order: getter.id,
                name,
                name_len,
                name_flag,
                code: format!("ptr @{}", method_symbol(&format!("__get_{}", getter.name))),
                entry: "ptr null".to_string(),
                param_count: 0,
                kind: KIND_GETTER,
                flags: at_home(getter),
                set_length: -1,
            });
        }
        for (prop, setter) in &class.setters {
            if class.static_accessor_fn_ids.contains(&setter.id) {
                continue;
            }
            let Some((name, name_len, name_flag)) = named(prop) else {
                continue;
            };
            members.push(Member {
                order: setter.id,
                name,
                name_len,
                name_flag,
                code: format!("ptr @{}", method_symbol(&format!("__set_{}", setter.name))),
                entry: "ptr null".to_string(),
                param_count: 1,
                kind: KIND_SETTER,
                flags: at_home(setter),
                set_length: expected_argument_count(&setter.params) as i32,
            });
        }
        for member in class.computed_members.iter().filter(|m| !m.is_static) {
            let f = &member.function;
            let kind = match member.kind {
                perry_hir::ClassComputedMemberKind::Method => KIND_METHOD,
                perry_hir::ClassComputedMemberKind::Getter => KIND_GETTER,
                perry_hir::ClassComputedMemberKind::Setter => KIND_SETTER,
            };
            // Known by its symbol: named here (the same rule as
            // `declared_symbol_member`), so it is an ordinary member.
            let symbol = declared_symbol_member(member, cid, fresh)
                .and_then(|s| named(&s))
                .map(|(name, len, _)| (name, len, FLAG_NAME_SYMBOL));
            let (name, name_len, name_flag) = symbol.unwrap_or(("ptr null".to_string(), 0, 0));
            members.push(Member {
                order: f.id,
                name,
                name_len,
                name_flag,
                code: format!("ptr @{}", method_symbol(&f.name)),
                entry: if super::string_pool::method_entries::computed_method_has_entry(
                    hir_module, member, cid, fresh,
                ) {
                    format!(
                        "ptr {}",
                        info_ref(&format!("{}__eclo", method_symbol(&f.name)))
                    )
                } else {
                    "ptr null".to_string()
                },
                param_count: f.params.len(),
                kind,
                flags: if kind != KIND_METHOD {
                    at_home(f)
                } else if f.params.last().is_some_and(|p| p.is_rest) {
                    FLAG_REST | reads_captures(f)
                } else {
                    reads_captures(f)
                },
                set_length: -1,
            });
        }
        let birth_shape =
            super::static_shape_ids::static_prototype_identity(cid).map_or(0, |(id, _)| id);
        let birth_layout_word = if birth_shape == 0 {
            crate::layout_ordinals::StaticWord::immediate(0)
        } else {
            crate::layout_ordinals::static_word(birth_shape)
        };
        let layout = layouts
            .families
            .get(&cid)
            .map_or("null".to_owned(), |_| format!("@perry_layout_class_{cid}"));
        // The creation split's table (`layout_desc::emit_module_layouts`
        // emits it beside the family's descriptors, in this module).
        let variants = layouts
            .families
            .get(&cid)
            .filter(|f| !f.variants.is_empty())
            .map_or("null".to_owned(), |_| {
                format!("@perry_family_variants_{cid}")
            });
        let default_derived = class.is_default_derived();
        let initializer = if default_derived {
            format!(
                "@{}",
                crate::symbol_names::default_fields(module_prefix, &class.name)
            )
        } else {
            "null".to_owned()
        };
        members.sort_by_key(|m| m.order);
        let members_symbol = format!("__perry_class_decl_members_{cid}");
        let symbol = crate::layout_ordinals::class_declaration_symbol(cid);
        let body = members
            .iter()
            .map(|m| {
                format!(
                    "{MEMBER_TYPE} {{ {}, {}, {}, i32 {}, i32 {}, i32 {}, i8 {}, i8 {}, i16 {} }}",
                    m.name,
                    m.code,
                    m.entry,
                    m.name_len,
                    m.order,
                    m.param_count,
                    m.kind,
                    m.flags | m.name_flag,
                    m.set_length,
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let members_global = if members.is_empty() {
            format!(
                "@{members_symbol} = private unnamed_addr constant [0 x {MEMBER_TYPE}] zeroinitializer"
            )
        } else {
            format!(
                "@{members_symbol} = private unnamed_addr constant [{} x {MEMBER_TYPE}] [{body}]",
                members.len()
            )
        };
        // Summary flags (runtime `CLASS_DECL_HAS_ACCESSORS` = 1,
        // `CLASS_DECL_HAS_COMPUTED` = 2). `CLASS_DECL_NAMES_POOLED` = 32: every
        // literal name above came from `strings`, which holds one global per
        // distinct name, so equal names share a pointer.
        let flags = if class.name.starts_with("__AnonShape_") {
            8
        } else {
            16
        } | 32
            | DECL_RECORD
            | if default_derived { 4 } else { 0 }
            | if super::string_pool::method_entries::has_instance_captures(class) {
                perry_abi::layouts::CLASS_DECL_INSTANCE_CAPTURES
            } else {
                0
            }
            | if constructs_only_super(class) {
                perry_abi::layouts::CLASS_DECL_ONLY_SUPER
            } else {
                0
            }
            | u32::from(members.iter().any(|m| m.kind != KIND_METHOD))
            | if members
                .iter()
                .any(|m| m.name_len == 0 && m.name == "ptr null")
            {
                2
            } else {
                0
            }
            | crate::lower_call::new_alloc::unlisted_inline_width_in(class, &|name| {
                hir_module.classes.iter().find(|c| c.name == name)
            })
            .min(perry_abi::layouts::CLASS_DECL_INLINE_WIDTH_MAX)
                << perry_abi::layouts::CLASS_DECL_INLINE_WIDTH_SHIFT;
        // R-CLASS-PROTO-IMAGE: the prototype's key records and their image
        // list cell, when this module emitted them for its static content
        // (`layout_desc::emit_prototype_key_lists`).
        let (proto_keys, proto_list) = if birth_shape == 0 {
            None
        } else {
            crate::layout_desc::prototype_key_list(module_prefix, cid)
        }
        .unwrap_or_else(|| ("null".to_owned(), "null".to_owned()));
        let length = class_spec_length(class);
        let (instance_fc, instance_keys, instance_rep, instance_node) =
            match instance_cells.get(&cid) {
                Some((cell, fc, rep)) => (
                    *fc,
                    format!(
                        "getelementptr (i8, ptr @{cell}, i64 {})",
                        crate::target_layout::GC_HEADER_SIZE_BYTES
                    ),
                    *rep as i64,
                    format!("@{cell}_node"),
                ),
                None => (0, "null".to_owned(), 0, "null".to_owned()),
            };
        // R-CLASS-DECL-IMAGE: the program table names an imaged class's
        // declaration from the seed unit, so its constant is hidden there.
        let linkage = if crate::layout_ordinals::class_decl_imaged(cid) {
            "hidden"
        } else {
            "private unnamed_addr"
        };
        // The field after the members pointer and three `i32`s.
        let birth_word = birth_layout_word.field(&symbol, 8 + 3 * 4);
        let kind = birth_layout_word.data_kind();
        let decl_global = format!(
            "@{symbol} = {linkage} {kind} {{ ptr, i32, i32, i32, i32, ptr, ptr, ptr, ptr, ptr, i32, i32, ptr, i64, ptr }} {{ ptr @{members_symbol}, i32 {}, i32 {birth_shape}, i32 {flags}, i32 {birth_word}, ptr {layout}, ptr {variants}, ptr {initializer}, ptr {proto_keys}, ptr {proto_list}, i32 {length}, i32 {instance_fc}, ptr {instance_keys}, i64 {instance_rep}, ptr {instance_node} }}",
            members.len()
        );
        out.push(ClassDeclarationGlobal {
            cid,
            symbol,
            globals: [members_global, decl_global],
            length,
        });
    }
    out
}

/// See [`perry_abi::layouts::CLASS_DECL_ONLY_SUPER`].
fn constructs_only_super(class: &perry_hir::Class) -> bool {
    let accessors = class.getters.iter().chain(&class.setters);
    class.is_default_derived()
        && class.fields.is_empty()
        && class.decorators.is_empty()
        && !class.methods.iter().any(|m| m.name.starts_with('#'))
        && !accessors.map(|(name, _)| name).any(|n| n.starts_with('#'))
        && !super::string_pool::method_entries::has_instance_captures(class)
}

#[cfg(test)]
mod tests {
    use super::constructs_only_super;
    use crate::codegen::class_hierarchy::tests::class;

    #[test]
    fn only_a_derived_class_with_nothing_of_its_own_constructs_only_super() {
        assert!(constructs_only_super(&class("C", Some("P"))));
        assert!(!constructs_only_super(&class("C", None)));
        let method = |name: &str| perry_hir::Function {
            id: 0,
            byte_offset: 0,
            name: name.to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: perry_hir::types::Type::Any,
            body: Vec::new(),
            is_async: false,
            is_generator: false,
            is_strict: true,
            construct_only: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
        };
        let with = |change: &dyn Fn(&mut perry_hir::Class)| {
            let mut class = class("C", Some("P"));
            change(&mut class);
            constructs_only_super(&class)
        };
        assert!(with(&|c| c.methods.push(method("open"))));
        assert!(!with(&|c| c.methods.push(method("#hidden"))));
        assert!(!with(&|c| c
            .getters
            .push(("#hidden".to_string(), method("get")))));
        assert!(!with(&|c| c.constructor = Some(method("constructor"))));
    }
}
