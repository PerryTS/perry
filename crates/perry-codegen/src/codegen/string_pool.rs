//! String pool emission. Split out of `codegen.rs` (now `codegen/mod.rs`).

use crate::codegen::class_declarations::DeclaredCells;
use std::collections::HashMap;

use crate::module::LlModule;
use crate::strings::StringPool;
use crate::types::{DOUBLE, I8, I32, I64, PTR, VOID};

use super::ctor_arity::{constructor_layout_params, imported_parent_ctor};
use super::helpers::scoped_static_method_name;
use perry_hir::expected_argument_count;

mod class_birth_image;
mod image;
pub(crate) use image::KEY_MAX_BYTE_LEN;
mod metadata_constants;
#[cfg(feature = "native-frontend-host")]
pub(super) mod native_definitions;

/// Bytes of an image string's `StringHeader`: its text follows them
/// (perry-runtime `fn_metadata::function_name_image`).
const IMAGE_STRING_HEADER_BYTES: usize = 20;

pub(super) fn image_pointer(entry: &crate::strings::StringEntry) -> String {
    image::pointer(entry)
}
/// The symbol of `entry`'s image string record (`perry_image_literal_*`, one
/// per spelling program-wide).
pub(crate) fn image_record_symbol(entry: &crate::strings::StringEntry) -> String {
    image::name(entry)
}
/// The image string record symbol of a string with these bytes (the same
/// rule as `image_record_symbol`: long strings are named by digest).
pub(crate) fn image_record_symbol_of(bytes: &[u8], is_wtf8: bool) -> String {
    image::name_of(bytes, is_wtf8)
}
/// Define `entry`'s image string record in `llmod` (WRT step 2): a unit that
/// emits no pool, such as the static seed unit, still defines the coalesced
/// record its atoms and key lists name.
pub(crate) fn emit_image_record(
    llmod: &mut LlModule,
    entry: &crate::strings::StringEntry,
) -> String {
    image::emit(llmod, entry)
}
/// R-CLASS-KEYS-IMAGE: the seed unit's key list cell (`stubs::seed_list_symbol`)
/// that class keys global `global_name` holds, when the driver imaged its
/// content: a literal content with a static identity (so it is one of the
/// program's seeds, published before main) whose keys are exactly the keys
/// this global lists, and whose list the seed unit images. The seed links
/// that cell first in every agent, so it is the canonical list module init
/// computed before (`js_build_class_keys_array` found it in the trie).
/// `None`: module init builds and mints as before.
pub(crate) fn imaged_class_keys_cell(
    image_keys: bool,
    global_name: &str,
    packed: &str,
    field_count: u32,
) -> Option<String> {
    if !image_keys {
        return None;
    }
    let shape = super::static_shape_ids::static_birth_content(global_name)?;
    // R-CLASS-KEY-CELL: a class content's key list is imaged too, as a row
    // of the seed unit.
    let class_content = matches!(shape.proto, super::static_shape_ids::BirthProto::Class(_));
    if !(shape.is_seedable() || class_content && field_count != 0)
        || !shape.constfn.is_empty()
        || shape.key_count != field_count
    {
        return None;
    }
    let listed = |bytes: &[u8]| -> Vec<Vec<u8>> {
        bytes
            .split(|b| *b == 0)
            .filter(|name| !name.is_empty())
            .map(<[u8]>::to_vec)
            .collect()
    };
    if listed(packed.as_bytes()) != listed(&shape.keys) {
        return None;
    }
    // The identity also enters this module's seed set (`note_guard_id`).
    let id = super::static_shape_ids::requested_shape_id_for_keys_global(global_name)?;
    let cell = crate::stubs::seed_list_symbol(&shape)?;
    if class_content {
        super::static_shape_ids::note_class_seed(id, &shape);
    }
    Some(cell)
}

/// The user address of image list cell `cell` as an i64 constant expression
/// (the raw array pointer `js_build_class_keys_array` returns).
fn class_keys_cell_address(cell: &str) -> String {
    format!(
        "ptrtoint (ptr getelementptr (i8, ptr @{cell}, i64 {}) to i64)",
        crate::target_layout::GC_HEADER_SIZE_BYTES
    )
}

/// The NaN-boxed pointer to the user address of image list cell `cell`, as a
/// constant expression (the value `js_nanbox_pointer` gives that address).
fn class_keys_cell_value(cell: &str) -> String {
    format!(
        "add (i64 ptrtoint (ptr getelementptr (i8, ptr @{cell}, i64 {}) to i64), i64 {})",
        crate::target_layout::GC_HEADER_SIZE_BYTES,
        crate::nanbox::i64_literal(crate::nanbox::POINTER_TAG)
    )
}

/// The seed list cell that class keys global `global` holds in module IR
/// `ir`, in the one form `ir`'s target emits: the global's static
/// initializer, or (`target_uses_runtime_boxed_images`) a zero global and one
/// module-init store of the same constant. `None` when the global holds no
/// cell in that form.
#[cfg(test)]
pub(crate) fn class_keys_cell_in<'a>(ir: &'a str, global: &str) -> Option<&'a str> {
    let triple = ir
        .lines()
        .find_map(|l| l.strip_prefix("target triple = \"")?.strip_suffix('"'))
        .expect("module IR names its target triple");
    let definition = ir
        .lines()
        .find(|l| l.starts_with(&format!("@{global} = ")))?;
    let value = if target_uses_runtime_boxed_images(triple) {
        if !definition.ends_with(" 0") {
            return None;
        }
        let ptr = format!(", ptr @{global}");
        let mut stores = ir
            .lines()
            .map(str::trim_start)
            .filter(|l| l.starts_with("store i64 add (i64 ptrtoint (") && l.ends_with(&ptr));
        let store = stores.next()?;
        assert!(stores.next().is_none(), "one store of @{global}'s cell");
        store
    } else {
        definition
    };
    value[value.find("@perry_seed_list_")? + 1..]
        .split([',', ' '])
        .next()
}

mod image_handles;
use image_handles::{
    emit_prepare_agent_strings, emit_runtime_boxed_image_handle, target_uses_runtime_boxed_images,
};
#[cfg(test)]
#[path = "string_pool/image_handles_tests.rs"]
mod image_handles_tests;
mod image_uses;

mod init_chunks;
use init_chunks::InitChunker;

/// What the module registers at its start beside its strings.
pub(crate) struct StringPoolInputs<'a> {
    pub(crate) agent_strings_tls: bool,
    /// #9188 follow-up: which registration spelling the name/source loops below
    /// may use. `_static` hands the registry the `@.str.N` constant itself
    /// instead of a slice to copy, which is sound only while this image stays
    /// mapped: true for an executable or a staticlib in a permanent host, NOT
    /// for a `dylib` plugin that `perry_plugin_unload` will `dlclose`
    /// ([`super::CompileOptions::permanent_image`]). See `runtime_decls`.
    pub(crate) permanent_image: bool,
    /// The seed unit carries the program seed image, and with it the empty
    /// key list cell (`CompileOptions::seed_image_emitted`).
    pub(crate) seed_image: bool,
    pub(crate) class_keys_init_data: &'a [super::static_shape_ids::ClassKeysInit],
    pub(crate) class_header_image_inits: &'a std::collections::HashMap<String, (u32, u64, u32)>,
    pub(crate) class_birth_reps: &'a HashMap<String, u64>,
    pub(crate) class_ids: &'a HashMap<String, u32>,
    pub(crate) classes: &'a HashMap<String, &'a perry_hir::Class>,
    /// The classes this module defines, by identity: the registration loops
    /// below (names, methods, static methods and their function-object
    /// entries, constructors, accessors) key each class by its ClassId, never
    /// by a name (`classes` above maps names, and two classes may share one).
    pub(crate) module_classes: &'a [perry_hir::Class],
    /// The lowered module: class method entries take their function kind
    /// from `perry_hir::fn_proto::FnProtoKind`.
    pub(crate) hir_module: &'a perry_hir::Module,
    pub(crate) layouts: &'a crate::layout_families::ProgramLayouts,
    /// #5592: user-visible `.name` overrides keyed by ClassId, for classes
    /// whose HIR registration key was uniquified away from their JS name.
    pub(crate) class_display_names: &'a HashMap<u32, String>,
    /// #9413: retained class SOURCE text keyed by ClassId, so `String(C)` /
    /// `C.toString()` return the class source instead of a synthesized
    /// `function C() { [native code] }`.
    pub(crate) class_source_text: &'a HashMap<u32, perry_hir::SourceText>,
    /// Wall 51: per-class standalone-constructor arity, accounting for the
    /// synthesized `super(...args)` forwarding ctor a no-own-ctor class with
    /// heritage inherits (its arity comes from the nearest ancestor ctor, which
    /// may be cross-module). Keyed by canonical class name. Overrides the naive
    /// `class.constructor.params.len()` (which is 0 for a no-own-ctor class) so
    /// the registered `total_params` matches the emitted ctor's real signature.
    pub(crate) ctor_arity_overrides: &'a HashMap<String, u32>,
    pub(crate) imported_class_ctors: &'a HashMap<String, super::opts::ImportedCtor>,
    pub(crate) closure_rest_params: &'a HashMap<u32, usize>,
    /// Declared ABI arity for non-rest closures, used for runtime padding.
    pub(crate) closure_arities: &'a HashMap<u32, u32>,
    /// ECMAScript-visible `.length` for all closures.
    pub(crate) closure_lengths: &'a HashMap<u32, u32>,
    /// Closure body func_ids that came from arrow function syntax.
    pub(crate) closure_arrow_functions: &'a std::collections::HashSet<u32>,
    /// Small direct arrow callbacks with an internal body that trusts their
    /// compiler-installed box-capture slots after exact-target resolution.
    pub(crate) trusted_box_closures:
        &'a std::collections::HashMap<u32, super::closure_collect::TrustedBoxClosure>,
    pub(crate) versioned_loop_callbacks: &'a std::collections::HashSet<u32>,
    /// Issue #653: wrappers (`__perry_wrap_<name>`) for top-level user functions
    /// that declare a rest param. Each entry is `(wrapper_symbol, fixed_arity)`
    /// — a fact of the WRAPPER's `JsFunctionInfo`, NOT the underlying user
    /// function's, because the wrapper is what a function value runs. Without
    /// it, calling a user
    /// function as a value through `js_closure_call_apply_with_spread` fed the
    /// raw spread elements into the wrapper's flat `(this, a0, a1)` signature
    /// instead of bundling args[fixed_arity..] into a real array — the rest
    /// param then read a single element's bits as if it were the rest array.
    pub(crate) user_fn_wrapper_rest: &'a [(String, usize)],
    /// Refs #915 (gap 1 from #899): subset of `closure_rest_params` whose
    /// rest param is the HIR-synthesized `arguments` array. Their infos say so,
    /// so the runtime bundles
    /// ALL passed args (not just the trailing tail) into the rest slot —
    /// matching JS spec semantics for `arguments.length`.
    pub(crate) closure_synthetic_arguments: &'a std::collections::HashSet<u32>,
    /// Mirror of `closure_synthetic_arguments` for the top-level user-fn
    /// wrapper path: each entry is `wrapper_symbol` whose underlying
    /// function has its synthesized `arguments` rest param.
    pub(crate) user_fn_wrapper_synthetic_arguments: &'a std::collections::HashSet<String>,
    /// Functions with both user `...rest` and a hidden raw-arguments slot need
    /// two arrays at dynamic dispatch: the user rest tail and all arguments.
    pub(crate) closure_rest_and_arguments: &'a std::collections::HashSet<u32>,
    pub(crate) user_fn_wrapper_rest_and_arguments: &'a std::collections::HashSet<String>,
    /// ABI param count for every top-level user-function wrapper
    /// (`__perry_wrap_<original_name>`): the declared arity in the wrapper's
    /// `JsFunctionInfo` (`.length`'s fallback). Entries for wrappers also
    /// present in `user_fn_wrapper_rest` are skipped (their rest fact rules).
    pub(crate) user_fn_wrapper_arity: &'a [(String, u32)],
    /// ECMAScript-visible `.length` for every top-level user-function wrapper.
    pub(crate) user_fn_wrapper_length: &'a [(String, u32)],
    /// Strict-mode user functions (wrapper or inline-closure symbols).
    /// Strict in their infos so call/apply/bind can apply spec
    /// OrdinaryCallBindThis (#4850).
    pub(crate) user_fn_wrapper_strict: &'a std::collections::HashSet<String>,
    /// `(wrapper_symbol, display_name)` for every top-level user function
    /// we want `console.log` / `util.inspect` to label with the original
    /// JS name. Each entry produces one `js_register_function_name_static` call
    /// in `__perry_init_strings_<prefix>` so the registry is populated
    /// before user code runs. See #1202.
    pub(crate) user_fn_display_names: &'a [(String, String)],
    /// #4101: `(wrapper_symbol, source_text)` for every user function whose
    /// original source we retained. Each entry produces one
    /// `js_register_function_source_static` call in `__perry_init_strings_<prefix>`
    /// so `fn.toString()` can reconstruct the source.
    pub(crate) user_fn_source: &'a [(
        String,
        std::borrow::Cow<'a, str>,
        bool,
        perry_hir::types::FuncId,
    )],
    /// The templates the module evaluates per evaluation (`ClassExprFresh`):
    /// their static methods' entries run in the function object's home.
    pub(crate) fresh_class_templates: &'a std::collections::HashSet<String>,
    /// The module's own global storage the collector must know.
    pub(crate) module_roots: &'a ModuleRoots,
}

/// Class id, name, symbol, parameter count, synthetic arguments, rest, length, order.
type MethodRow = (u32, String, String, u32, bool, bool, u32, u32);

type StaticMethodRow = (u32, String, String, u32, bool, u32, u32, bool, bool);

/// Emit executable literals and their handles directly into image data.
/// Unloadable outputs retain the owned-string bootstrap. The init function
/// also installs the module's function and class metadata.
///
/// The string pool was constructed with a `module_prefix`, so every
/// `entry.bytes_global` / `entry.handle_global` is already prefixed.
/// Emission uses those names directly — no extra prefixing here.
pub(super) fn emit_string_pool(
    llmod: &mut LlModule,
    strings: &StringPool,
    module_prefix: &str,
    StringPoolInputs {
        agent_strings_tls,
        permanent_image,
        seed_image,
        class_keys_init_data,
        class_header_image_inits,
        class_birth_reps,
        class_ids,
        classes,
        module_classes,
        hir_module,
        layouts,
        class_display_names,
        class_source_text,
        ctor_arity_overrides,
        imported_class_ctors,
        closure_rest_params,
        closure_arities,
        closure_lengths,
        closure_arrow_functions,
        trusted_box_closures,
        versioned_loop_callbacks,
        user_fn_wrapper_rest,
        closure_synthetic_arguments,
        user_fn_wrapper_synthetic_arguments,
        closure_rest_and_arguments,
        user_fn_wrapper_rest_and_arguments,
        user_fn_wrapper_arity,
        user_fn_wrapper_length,
        user_fn_wrapper_strict,
        user_fn_display_names,
        user_fn_source,
        fresh_class_templates,
        module_roots,
    }: StringPoolInputs<'_>,
) {
    let empty_layouts = crate::layout_families::ProgramLayouts::default();
    let layouts = if permanent_image {
        layouts
    } else {
        &empty_layouts
    };
    let image_literals = permanent_image;
    // Mach-O chained fixups can rewrite the high bytes of an absolute
    // relocation, corrupting a NaN-boxed STRING_TAG. Keep the image-resident
    // string objects, but form their boxed handles through the runtime ABI.
    let runtime_boxed_images =
        image_literals && target_uses_runtime_boxed_images(&llmod.target_triple);
    for entry in strings.iter() {
        let image = image_literals.then(|| image::emit(llmod, entry));
        // .rodata bytes — `[N+1 x i8]` because we include the null terminator.
        llmod.add_named_string_constant(&entry.bytes_global, entry.byte_len + 1, &entry.escaped_ir);
        if entry.dispatch_used {
            let (bytes, flags) = if let Some(key) = &image {
                (
                    format!("getelementptr (i8, ptr {key}, i64 20)"),
                    i32::from(entry.is_wtf8) | 2,
                )
            } else {
                (format!("@{}", entry.bytes_global), i32::from(entry.is_wtf8))
            };
            llmod.add_raw_global(format!(
                "@{} = private unnamed_addr constant {{ i32, i32, i64, ptr }} {{ i32 {}, i32 {}, i64 {}, ptr {} }}",
                entry.dispatch_global, entry.byte_len, flags,
                crate::nanbox::i64_literal(entry.dispatch_hash), bytes
            ));
        }
        if let Some(literal) = &image {
            if runtime_boxed_images {
                // One word for every agent, so no thread-local slot: the
                // literal lies in the image. The first agent that prepares
                // the pool stores it (`emit_prepare_agent_strings`).
                llmod.add_internal_global(&entry.handle_global, DOUBLE, "0.0");
                continue;
            }
            let init = format!(
                "bitcast (i64 add (i64 ptrtoint (ptr {literal} to i64), i64 {}) to double)",
                crate::nanbox::i64_literal(0x7fff_0000_0000_0000)
            );
            llmod.add_raw_global(format!(
                // Boxed consumers keep one preinitialized read. Raw consumers are
                // folded to the image pointer below, avoiding tag work without
                // making typed property reads depend on this opaque load.
                "@{} = internal externally_initialized constant double {}",
                entry.handle_global, init
            ));
        } else if agent_strings_tls {
            llmod.add_internal_thread_local_global(&entry.handle_global, DOUBLE, "0.0");
        } else {
            llmod.add_internal_global(&entry.handle_global, DOUBLE, "0.0");
        }
    }

    let packed_global_names = metadata_constants::packed_keys(
        llmod,
        module_prefix,
        class_keys_init_data.iter().map(|entry| entry.1.as_str()),
    );
    let user_fn_name_constants = metadata_constants::function_names(
        llmod,
        strings,
        module_prefix,
        image_literals,
        user_fn_display_names,
    );

    let strings_outlive_registry = permanent_image;
    let (user_fn_source_constants, class_source_constants) =
        super::retained_source_pool::prepare_ranges(
            llmod,
            module_prefix,
            user_fn_source,
            classes,
            class_ids,
            class_source_text,
            strings_outlive_registry,
        );

    // Prepare local names before init_fn borrows llmod; imports register at their definer.
    let local_classes: Vec<(u32, &perry_hir::Class)> = module_classes
        .iter()
        .filter(|c| c.id != 0)
        .map(|c| (c.id, c))
        .collect();
    let mut named_class_name_constants: Vec<(u32, String, usize)> = Vec::new();
    {
        let mut named: Vec<(u32, String)> = Vec::new();
        for &(cid, class) in &local_classes {
            let class_name = &class.name;
            // The layouts of an object literal and of a module's `exports` are
            // no class of the program. The runtime takes a named id for one:
            // `console.log` printed the name, and `assert.deepStrictEqual`
            // held the prototypes different.
            if !class_name.starts_with("__AnonShape_") && !class.is_declared_keys_record() {
                // #5592: prefer the recorded JS name when the registration
                // key was uniquified (e.g. a second `C = class {…}`).
                let js_name = class_display_names
                    .get(&cid)
                    .cloned()
                    .unwrap_or_else(|| class_name.clone());
                named.push((cid, js_name));
            }
        }
        named.sort_by_key(|a| a.0);
        named.dedup_by_key(|(cid, _)| *cid);
        for (cid, name) in named {
            let (const_name, byte_len) = llmod.add_string_constant(&name);
            named_class_name_constants.push((cid, const_name, byte_len));
        }
    }

    // R-CLASS-KEYS-IMAGE: a class keys global whose content the seed unit
    // images holds that list cell from the link on (one decision per global,
    // read again by the module-init loop below, which then emits nothing for
    // it). Where static data cannot carry a tagged pointer, module init stores
    // the value once, without a call.
    let image_keys = permanent_image;
    let imaged_keys_cells: Vec<Option<String>> = class_keys_init_data
        .iter()
        .map(|(global_name, packed, field_count, _, _)| {
            // R-CLASS-KEY-CELL B1: no keys: the seed image's empty list
            // cell, the trie root's list in every agent.
            if *field_count == 0 && image_keys && seed_image {
                return Some(crate::stubs::EMPTY_KEY_LIST_SYMBOL.to_owned());
            }
            imaged_class_keys_cell(image_keys, global_name, packed, *field_count)
        })
        .collect();
    // R-CLASS-KEY-CELL: module init builds no list for an imaged class
    // content, so the class keys memo and the class's shape-cache slot get no
    // init entry; the class declaration (its static record) carries the cell,
    // its field count and the birth rep the build gave the slot's shape. An
    // imported stub's class is answered by its definer's record.
    let class_ids_by_keys_name = super::static_shape_ids::ClassIdsByKeysName::new(class_ids);
    let births: Vec<super::static_shape_ids::ClassBirth> = class_keys_init_data
        .iter()
        .map(|entry| {
            super::static_shape_ids::class_birth(
                module_prefix,
                entry,
                class_header_image_inits,
                class_birth_reps,
                &class_ids_by_keys_name,
            )
        })
        .collect();
    let mut instance_cells: HashMap<u32, (String, u32, u64)> = HashMap::new();
    {
        let mut globals_of: HashMap<u32, usize> = HashMap::new();
        for birth in births.iter().filter(|b| !b.literal) {
            *globals_of.entry(birth.class_id).or_default() += 1;
        }
        for (idx, entry) in class_keys_init_data.iter().enumerate() {
            let birth = &births[idx];
            if birth.literal || imaged_keys_cells[idx].is_none() {
                continue;
            }
            if !local_classes.iter().any(|(cid, _)| *cid == birth.class_id) {
                continue;
            }
            // One local class, one keys global (`class_key_tables`: a stub
            // named like a local class is skipped, and a stub resolves to its
            // import's id), so the record names one list.
            assert_eq!(
                globals_of[&birth.class_id], 1,
                "local class {}: more than one keys global names it",
                birth.class_id
            );
            let cell = imaged_keys_cells[idx].clone().expect("checked above");
            let rep = class_birth_reps.get(&entry.0).copied().unwrap_or(0);
            instance_cells.insert(birth.class_id, (cell, entry.2, rep));
        }
    }
    // Every image list names its node (`stubs`): the record (above) and the
    // class's mint (below) carry it.
    let node_cells: std::collections::BTreeSet<&String> =
        imaged_keys_cells.iter().flatten().collect();
    for cell in node_cells {
        llmod.add_external_global(&format!("{cell}_node"), I32);
    }
    {
        let mut declared = std::collections::HashSet::new();
        for (entry, cell) in class_keys_init_data.iter().zip(&imaged_keys_cells) {
            let Some(cell) = cell else { continue };
            if declared.insert(cell.clone()) {
                llmod.add_external_global(cell, I8);
            }
            if !runtime_boxed_images {
                llmod.set_zero_global_initializer(&entry.0, &class_keys_cell_value(cell));
            }
        }
    }

    // Emit per-class typed-shape raw-f64 and pointer-mask globals. Empty masks
    // emit no storage. Must run BEFORE
    // `init_fn = llmod.define_function(...)` because that call holds a
    // mutable borrow of `llmod` for the lifetime of the function/block
    // used by everything below.
    for (global_name, _packed, _field_count, raw_mask_words, pointer_mask_words) in
        class_keys_init_data.iter()
    {
        if !raw_mask_words.is_empty() {
            let mask_global =
                crate::typed_shape::raw_f64_mask_global_name_from_keys_global(global_name);
            let words = raw_mask_words
                .iter()
                .map(|word| format!("i64 {}", word))
                .collect::<Vec<_>>()
                .join(", ");
            llmod.add_raw_global(format!(
                "@{} = private unnamed_addr constant [{} x i64] [{}]",
                mask_global,
                raw_mask_words.len(),
                words
            ));
        }
        if !pointer_mask_words.is_empty() {
            let mask_global = crate::typed_shape::mask_global_name_from_keys_global(global_name);
            let words = pointer_mask_words
                .iter()
                .map(|word| format!("i64 {}", word))
                .collect::<Vec<_>>()
                .join(", ");
            llmod.add_raw_global(format!(
                "@{} = private unnamed_addr constant [{} x i64] [{}]",
                mask_global,
                pointer_mask_words.len(),
                words
            ));
        }
    }

    // #5391 function splitting: a large bundle interns ~190K strings AND
    // registers tens of thousands of closures/classes/functions; emitting all of
    // that into ONE `__perry_init_strings` function produced a single ~32MB /
    // ~400K-instruction basic block that LLVM handles superlinearly (~36 min).
    // Every init
    // op below is independent (each writes its own global or a runtime registry;
    // no SSA value flows between ops), so emit ALL of them — string allocation
    // and every registration loop — through `chunker`, which spills them into a
    // sequence of small `*_chunkN` functions. The entry function then just calls
    // the chunks in order. Combined with codegen-unit splitting, the chunks
    // bin-pack evenly across units instead of one unit carrying the monolith.
    let ops_per_chunk: usize = std::env::var("PERRY_STRING_INIT_CHUNK_SIZE")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(4000);
    let mut chunker = InitChunker::new(
        llmod,
        format!("__perry_agent_strings_{}", module_prefix),
        ops_per_chunk,
    );

    // Image literals register nothing: the agent's atom table is born holding
    // every image string of the section (perry-runtime `string::intern`).
    for entry in strings
        .iter()
        .filter(|_| !image_literals || runtime_boxed_images)
    {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        let handle_ref = format!("@{}", entry.handle_global);
        let nanboxed = if runtime_boxed_images {
            emit_runtime_boxed_image_handle(blk, entry)
        } else {
            let bytes_ref = format!("@{}", entry.bytes_global);
            let len_str = entry.byte_len.to_string();
            // Every pool literal is an immortal image string. Short UTF-8
            // keys share the agent's atom identity; long, empty and WTF-8
            // literals use the same image allocation funnel without entering
            // the atom index.
            let hash = crate::nanbox::i64_literal(entry.dispatch_hash);
            let wtf8 = if entry.is_wtf8 { "1" } else { "0" };
            let handle = blk.call(
                I64,
                "js_string_pool_atom",
                &[
                    (PTR, &bytes_ref),
                    (I32, &len_str),
                    (I64, &hash),
                    (I32, wtf8),
                ],
            );
            blk.call(DOUBLE, "js_nanbox_string", &[(I64, &handle)])
        };
        image_handles::emit_pool_handle_store(blk, &nanboxed, &handle_ref, image_literals);
    }

    let string_chunks = chunker.finish();
    let agent_strings_name = format!("__perry_prepare_agent_strings_{}", module_prefix);
    emit_prepare_agent_strings(
        llmod,
        &agent_strings_name,
        module_prefix,
        true,
        agent_strings_tls,
        runtime_boxed_images,
        &string_chunks,
    );

    let mut chunker = InitChunker::new(
        llmod,
        format!("__perry_init_strings_{}", module_prefix),
        ops_per_chunk,
    );

    let register_class_source_fn = if strings_outlive_registry {
        "js_register_class_source_static"
    } else {
        "js_register_class_source"
    };
    // Register only the descriptor owner. No function addresses or names are
    // indexed at startup. Unloadable images copy at this ownership boundary.
    let owner = chunker.module().function_metadata_owner_symbol();
    chunker.roll_if_full();
    chunker.current_block().call_void(
        "js_register_function_metadata",
        &[
            (PTR, &format!("@{owner}")),
            (I32, if strings_outlive_registry { "1" } else { "0" }),
        ],
    );
    debug_assert!(
        user_fn_source_constants.is_empty(),
        "every retained source has a canonical info"
    );
    let _ = user_fn_name_constants;

    // #11420: every input to a class's birth [[Prototype]] identity
    // (`shapes::class_proto_id`: the anon-shape set and the generic-origin
    // edge) must be registered BEFORE the keys loop below mints the class's
    // ShapeId. The mint records `class_proto_id(cid)` in the descriptor, and
    // `try_birth_stamp_preinstalled_shape` compares it with
    // `object_proto_id(obj)` at every allocation. Registered after the mint,
    // the two disagreed for EVERY object literal: each allocation declined
    // the module-init ShapeId and was stamped with a second, freshly minted
    // one, so every guarded class-field read of a literal (a literal method's
    // `this.a`, `it.n` on a returned `{ n, warm }`) missed its shape check
    // and fell to the by-name lookup, ~900 instructions per read.
    // #7575: register the GENERIC class a monomorphized specialization came
    // from. `class Gen<T> {}` + `new Gen<number>()` emits a second class
    // `Gen$num` carrying its own class id, and the instance is stamped with
    // that id — but `x instanceof Gen` resolves the RHS to the GENERIC's id,
    // which is in no parent chain, so the walk answered `false` for the class
    // the user wrote. This is a distinct edge from the parent one on purpose:
    // `CLASS_REGISTRY`'s chain also resolves `super()`, static-method lookup
    // and vtable dispatch, so it must keep pointing at the real base.
    let mut origin_pairs: Vec<(u32, u32)> = Vec::new();
    for (name, &cid) in class_ids.iter() {
        let Some(class) = classes.get(name) else {
            continue;
        };
        let Some(generic_name) = &class.specialized_from else {
            continue;
        };
        if let Some(&generic_cid) = class_ids.get(generic_name)
            && generic_cid != 0
            && generic_cid != cid
        {
            origin_pairs.push((cid, generic_cid));
        }
    }
    origin_pairs.sort_unstable();
    for (cid, generic_cid) in origin_pairs {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        blk.call_void(
            "js_register_class_generic_origin",
            &[(I32, &cid.to_string()), (I32, &generic_cid.to_string())],
        );
    }

    // Class role descriptors must precede every role-dependent shape birth.
    let declarations = super::class_declarations::class_declaration_globals(
        hir_module,
        &local_classes,
        strings,
        module_prefix,
        &mut |body| {
            chunker.roll_if_full();
            chunker.current_block().fn_info_ref(body)
        },
        DeclaredCells {
            layouts,
            fresh: &fresh_class_templates
                .iter()
                .filter_map(|name| class_ids.get(name).copied())
                .collect(),
            instance_cells: &instance_cells
                .iter()
                .map(|(cid, (cell, fc, rep))| (*cid, (cell.clone(), *fc, *rep)))
                .collect(),
        },
    );
    // R-CLASS-RECORD-STATIC: the classes whose declaration is their static
    // record, with the `.length` it carries.
    let records: HashMap<u32, u32> = declarations.iter().map(|d| (d.cid, d.length)).collect();
    // R-CLASS-KEY-CELL: an imaged local class builds no list at init, so its
    // record is the only answer for the class keys memo and slot readers.
    for cid in instance_cells.keys() {
        assert!(
            records.contains_key(cid),
            "class {cid}'s keys global holds an image cell but the class has no declaration record"
        );
    }
    for decl in declarations {
        for global in decl.globals {
            chunker.module().add_raw_global(global);
        }
        // R-CLASS-DECL-IMAGE: the program table names this declaration;
        // module init registers it only in a catalog-only image.
        if crate::layout_ordinals::class_decl_imaged(decl.cid) {
            continue;
        }
        chunker.roll_if_full();
        chunker.current_block().call_void(
            "js_register_class_declaration",
            &[
                (I32, &decl.cid.to_string()),
                (PTR, &format!("@{}", decl.symbol)),
            ],
        );
    }

    // Build per-class keys arrays via js_build_class_keys_array,
    // store the result in the per-class keys global. Done ONCE at
    // module init; every `new ClassName()` call from then on does a
    // single global load + inline allocator call (no SHAPE_CACHE
    // lookup, no js_build_class_keys_array overhead).
    for (idx, (global_name, packed, field_count, _raw_mask_words, _pointer_mask_words)) in
        class_keys_init_data.iter().enumerate()
    {
        let birth = &births[idx];
        chunker.roll_if_full();
        let blk = chunker.current_block();
        let imaged = imaged_keys_cells[idx].as_deref();
        if let Some(cell) = imaged {
            // R-CLASS-KEYS-IMAGE: the global is the seed's list cell from the
            // link on: no build, no root (the cell is an immortal image object
            // holding image strings; nothing ever moves or frees it).
            if runtime_boxed_images {
                blk.store(
                    I64,
                    &class_keys_cell_value(cell),
                    &format!("@{global_name}"),
                );
            }
            if birth.literal && *field_count != 0 {
                // The shape global is the content's static word, and the seed
                // published that record before main: no mint, no header image.
                continue;
            }
            if birth.shape.as_ref().is_some_and(|s| s.is_empty_ordinary())
                && super::static_shape_ids::requested_shape_id_for_keys_global(global_name)
                    .is_some()
            {
                // The declared empty ordinary layout: its record is the native
                // row every agent is created with.
                continue;
            }
        }
        // R-CLASS-ROW: the record of an imaged keyed class content with a
        // static identity is a row of the seed, published before main: no
        // mint. Only the class's keyless birth content may be left to publish.
        let deferred_keys = !birth.literal
            && *field_count != 0
            && !classes.values().any(|class| {
                class_ids.get(&class.name) == Some(&birth.class_id)
                    && crate::lower_call::new_alloc::keys_defined_at_birth(class)
            });
        if imaged.is_some()
            && !birth.literal
            && *field_count != 0
            && super::static_shape_ids::requested_shape_id_for_keys_global(global_name).is_some()
            && birth
                .shape
                .as_ref()
                .is_some_and(crate::layout_ordinals::class_row_published)
        {
            if let Some(&(image_class_id, _, _)) = class_header_image_inits.get(global_name) {
                class_birth_image::emit(
                    blk,
                    global_name,
                    image_class_id,
                    birth.wide_live.max(*field_count),
                    deferred_keys,
                    seed_image,
                );
            }
            continue;
        }
        // The birth's class id, typed-ness and live bound come from the ONE
        // derivation the driver's pre-pass also uses to name this birth's
        // content (`static_shape_ids::class_birth`); `requested` is that
        // content's static id — the definer's for a structural stub of the
        // definer's facts — (0 = none).
        let class_id = birth.class_id;
        let requested = super::static_shape_ids::requested_shape_id_for_keys_global(global_name)
            .unwrap_or(0)
            .to_string();
        let cid_str = class_id.to_string();
        // A literal birth names the plain prototype (`BirthProto::Literal`), so
        // its shape mints pass class id 0, exactly as the startup literal seed
        // (`js_layout_seed_plain`) does. Passing the anonymous class's own id was
        // equivalent only while that id had no vtable class: per-module class
        // ids collide, so an `__AnonShape_*` id can also be another module's
        // DECLARED class, and the mint then derived that class's prototype --
        // different facts under the one static id the driver assigned to this
        // content, which the mint refuses with an abort. The keys array still
        // carries the real id (`js_build_class_keys_array` above).
        let mint_cid_str = if birth.literal {
            "0".to_string()
        } else {
            cid_str.clone()
        };
        let fc_str = field_count.to_string();
        let packed_ref = if packed.is_empty() {
            "null".to_string()
        } else {
            format!("@{}", packed_global_names[idx])
        };
        let len_str = packed.len().to_string();
        // Charter step 5, T1: the birth rep rides every class mint
        // (`typed_shape::class_birth_rep_in`, one decision for the mint, the
        // inline allocation's birth fill and the store precheck), the shape
        // cache's mint beside the keys included: an outlined birth from that
        // entry carries it. It is part of the content, so the static id
        // already names it.
        let rep_str = class_birth_reps
            .get(global_name)
            .copied()
            .unwrap_or(0)
            .to_string();
        // R-CLASS-KEY-CELL: an imaged class content mints on its cell (the
        // canonical list of its keys in every agent: the seed linked it first).
        let arr = if let Some(cell) = imaged {
            class_keys_cell_address(cell)
        } else {
            blk.call(
                I64,
                "js_build_class_keys_array",
                &[
                    (I32, &cid_str),
                    (I32, &fc_str),
                    (PTR, &packed_ref),
                    (I32, &len_str),
                    (I64, &rep_str),
                ],
            )
        };
        let global_ref = format!("@{}", global_name);
        if imaged.is_none() {
            let keys_value = blk.call(DOUBLE, "js_nanbox_pointer", &[(I64, &arr)]);
            crate::expr::emit_root_nanbox_store_on_block(blk, &keys_value, &global_ref);
            // #5042: register the per-class keys global as a GC root so the
            // evacuation rewrite pass fixes up its encoded pointer after the keys
            // array is moved. The array lives in the longlived (old-gen) arena
            // and is held alive by the shape-cache scanner, so old-page defrag
            // (C4b) can relocate it; without registering this slot the codegen
            // global keeps a stale pointer and every `new ClassName()` afterwards
            // builds an instance over a forwarded/freed keys array. Mirrors the
            // module-var data-table and string-handle registrations above (this
            // global holds a JSValue word; pointer consumers unbox that word,
            // and marking/evacuation use the same precise source decoder).
            let addr_i64 = blk.ptrtoint(&global_ref, I64);
            blk.call_void("js_gc_register_global_root", &[(I64, &addr_i64)]);
        }

        // #6759 C3 rung 2: mint the canonical ShapeId beside the canonical
        // keys array. Every compiled `new C()` path loads this immutable u32
        // and writes it into the receiver's shape word at birth. The keys
        // global is registered first, so the shape record and every future
        // instance refer to the rooted/rewriteable canonical array.
        // The static birth id names the full (keys, live bound, class/proto,
        // rep) content. The same rep is passed to a lazy mint when no static
        // id is available, so every birth route installs the same facts.
        let shape_id = if requested != "0" {
            // Design step 4: the per-class mint with the driver's static id.
            // Class registration precedes every instance, so this is the first
            // mint of these facts in the agent unless an importing module's
            // own mint of the same content (same id) already ran.
            let live = if birth.wide_live > 0 {
                birth.wide_live
            } else {
                *field_count
            };
            // R-CLASS-KEY-CELL: a mint on an image cell takes the node the
            // seed births the cell on, so it starts from the node, not the
            // content (no trie walk, no memo lookup).
            let node = match imaged {
                Some(cell) => blk.load(I32, &format!("@{cell}_node")),
                None => (perry_abi::facts::NO_NODE as i32).to_string(),
            };
            blk.call(
                I32,
                "js_object_layout_for_class_keys_static",
                &[
                    (I64, &arr),
                    (I32, &fc_str),
                    (I32, &live.to_string()),
                    (I32, &mint_cid_str),
                    (
                        PTR,
                        &format!(
                            "@{}",
                            crate::layout_ordinals::request_symbol(
                                requested.parse().expect("identity")
                            )
                        ),
                    ),
                    (I64, &rep_str),
                    (I32, &node),
                ],
            )
        } else {
            // The class id rides along: a birth shape names the prototype
            // its class implies ([[Prototype]] is a shape fact).
            // A class born WIDE (constructor key-add slack) gets a birth
            // shape whose live bound is the widened slot count its header
            // image allocates (`codegen/mod.rs`, `birth_live`).
            match birth.wide_live {
                birth_live if birth_live > 0 => blk.call(
                    I32,
                    "js_object_layout_for_class_keys_live",
                    &[
                        (I64, &arr),
                        (I32, &fc_str),
                        (I32, &birth_live.to_string()),
                        (I32, &mint_cid_str),
                        (I64, &rep_str),
                    ],
                ),
                _ => blk.call(
                    I32,
                    "js_object_layout_for_class_keys",
                    &[
                        (I64, &arr),
                        (I32, &fc_str),
                        (I32, &mint_cid_str),
                        (I64, &rep_str),
                    ],
                ),
            }
        };
        let shape_global = format!(
            "@{}",
            crate::typed_shape::shape_id_global_name_from_keys_global(global_name)
        );
        if requested == "0" {
            blk.store(I32, &shape_id, &shape_global);
        }

        // #8122: compose the class's inline-`new` header image —
        // `[packed GcHeader word | class_id | ShapeId << 32]` — beside the
        // ShapeId it consumes, ONCE. Every inline allocation of this class
        // then stores its 16-byte header prefix with one `<2 x i64>` store
        // instead of composing the pair per site (or per call in a recursive
        // allocator). The packed word came from
        // `target_layout::inline_alloc_gc_packed`, the same derivation the
        // site performs and cross-checks before it trusts this global.
        if let Some(&(image_class_id, _, _)) = class_header_image_inits.get(global_name) {
            class_birth_image::emit(
                blk,
                global_name,
                image_class_id,
                birth.wide_live.max(*field_count),
                deferred_keys,
                seed_image,
            );
        }
    }

    // Register parent edges for the classes this module defines.
    // The runtime allocators do this on every alloc; the inline
    // bump allocator skips it. Without this one-time call, the
    // CLASS_REGISTRY misses the `child → parent` edge and walks of
    // the inheritance chain (e.g. `instanceof Shape` on a `Square`
    // where `Square extends Rectangle extends Shape`) terminate
    // prematurely. We emit one call per inheriting class, sorted by
    // class id for deterministic ordering.
    let mut parent_pairs: Vec<(u32, u32)> = Vec::new();
    // Imported class stubs describe lookup in this module; their defining
    // module publishes the parent edge. Repeating it here duplicates startup
    // work and makes unrelated function partitioning depend on an import's
    // native parent. Definition identity also avoids repeating the same edge
    // through self-binding aliases.
    for class in module_classes {
        // Case 2c (E2a): a family class's parent edge is its family's parent:
        // the whole program's resolution of its heritage
        // (`layout_families::parents`), which every module's birth decision
        // reads. The edge and the family layout have one source, so the
        // runtime parent of a family class is its family parent from the
        // init prelude on: no birth compares them.
        if let Some(family) = layouts.families.get(&class.id) {
            if family.parent_class_id != 0 {
                parent_pairs.push((class.id, family.parent_class_id));
            }
            continue;
        }
        if let Some(parent_name) = &class.extends_name {
            if let Some(&parent_cid) = class_ids.get(parent_name) {
                if parent_cid != 0 {
                    parent_pairs.push((class.id, parent_cid));
                }
            } else if let Some(reserved) =
                crate::expr::builtin_parent_reserved_class_id(parent_name)
            {
                // `class S extends Array {}` — the parent is a built-in
                // with a reserved runtime class id, not a user class. Wire
                // the edge so `new S() instanceof Array` walks the chain to
                // the reserved id and matches. Refs class/subclass-builtins.
                parent_pairs.push((class.id, reserved));
            }
        }
    }
    parent_pairs.sort_unstable();
    for (cid, parent_cid) in parent_pairs {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        blk.call_void(
            "js_register_class_parent",
            &[(I32, &cid.to_string()), (I32, &parent_cid.to_string())],
        );
    }

    // Issue #392: register every user class method in the runtime
    // VTABLE_REGISTRY so cross-module callers can dispatch via
    // `js_native_call_method` even when the codegen of the calling
    // module can't see the class definition. Same-module calls
    // already resolve through the static idispatch tower in
    // `lower_call.rs` (which iterates `ctx.classes` to find
    // implementors); cross-module calls fall through to
    // `js_native_call_method`, which reads the receiver's class_id
    // and looks up the vtable.
    //
    // Only register classes DEFINED in this module — `class_ids` may
    // include imported classes (Changeset imported from `shared.ts`
    // into `main.ts` for `new Changeset()`), but the `perry_method_*`
    // symbols for those live in the defining module's object file.
    // Each module's init registers its own classes; the linker
    // ensures all init functions run before main.
    // (class_id, name, llvm_symbol, total_param_count, has_synth_args,
    // has_rest, spec_length, definition_order)
    let mut method_triples: Vec<MethodRow> = Vec::new();
    // #1788: (cid, static-method name, perry_static_* symbol, param_count,
    // has_rest). Registered into the runtime CLASS_STATIC_METHODS table so a
    // subclass whose parent is a class-expression value inherits the parent's
    // static methods (`class Sub extends make(...) {}; Sub.greet()`); has_rest
    // tells the dispatcher to bundle trailing args for a `...rest` param.
    let mut static_method_triples: Vec<StaticMethodRow> = Vec::new();
    let mut computed_static_entries: Vec<StaticMethodEntry> = Vec::new();
    // #1787: (cid, standalone-constructor symbol, total_param_count).
    // Registered into CLASS_CONSTRUCTORS so `new <classObjectValue>()` (a
    // class-expression value constructed dynamically) can replay the class's
    // constructor + field initializers on the new instance. Only consulted by
    // the heap-class-object arm of `js_new_function_construct`, so it's
    // behavior-neutral for top-level class declarations (INT32 ref `new`).
    // (cid, symbol, total_param_count, sig_cap_count). #5957: `sig_cap_count`
    // is how many TRAILING params are synthesized `__perry_cap_*` capture
    // params IN THE SIGNATURE — the runtime construct dispatchers split the
    // user/cap boundary from this (signature truth), not the decl-site snapshot
    // length, which mis-split dynamic-parent (capless-sig-with-snapshot) ctors.
    let mut ctor_triples: Vec<(u32, String, u32, u32)> = Vec::new();
    // Per-class-id ctor synth/rest flags (has_synthetic_arguments, has_rest)
    // so the `super(...spread)` runtime apply path packs a pass-through parent
    // ctor's `arguments` / rest slot correctly (a zero-declared-param parent
    // that reads `arguments`, e.g. tsc's emitted pass-through ctor), plus the
    // rest param's position (in USER params, -1 when none) so a member-new
    // (`new ns.Sub(opts)` → js_new_function_construct → js_native_call_value)
    // BUNDLES trailing args into the rest array (#wall3). Without that the
    // rest param binds to the first arg as a scalar (a=opts, not [opts]) and
    // `super(...args)` spreads a bare object → 0x400000000 mis-box → crash
    // (Next.js `new c.AppPageRouteModule({...})`). A fact of the class's
    // constructor table, keyed by class id like every other one.
    let mut ctor_flag_regs: Vec<(u32, bool, bool, i64)> = Vec::new();
    for &(cid, class) in &local_classes {
        let class_name = &class.name;
        for method in &class.methods {
            let llvm_name = crate::symbol_names::method(module_prefix, class_name, &method.name);
            let has_synth_args = method
                .params
                .last()
                .map(|p| p.arguments_object.is_some())
                .unwrap_or(false);
            // A trailing user rest param (`method(a, ...rest)`) — distinct from
            // the synthesized-`arguments` param above. The runtime needs this
            // so an apply/dynamic dispatch (`recv.method(...spread)`) bundles
            // the call args into the rest array instead of passing `rest =
            // args[0]` as a scalar (marked's `this.use(...e)` blocker).
            // A method that reads `arguments` after declaring `...rest` has
            // two trailing array parameters in HIR: `[...rest, arguments]`.
            // Looking only at the final (synthetic) slot loses the user-rest
            // bit, so bound/runtime vtable dispatch packs a single array and
            // binds the first scalar argument directly to `rest`.
            let has_rest = method
                .params
                .iter()
                .any(|p| p.is_rest && p.arguments_object.is_none());
            // Distinct from the total param_count used for call dispatch.
            let spec_length = expected_argument_count(&method.params);
            method_triples.push((
                cid,
                method.name.clone(),
                llvm_name,
                method.params.len() as u32,
                has_synth_args,
                has_rest,
                spec_length,
                method.id,
            ));
        }
        // #1788: static methods are emitted as `perry_static_*` (no `this`
        // param). Collect them for the runtime CLASS_STATIC_METHODS table.
        for sm in &class.static_methods {
            // A `static { }` block is lowered to a synthetic static method the
            // class's initializer calls directly. It is not a member: never
            // registered, so no reflection (`Reflect.ownKeys(C)`) can see it.
            if sm.name.starts_with("__perry_static_init_") {
                continue;
            }
            let llvm_name = scoped_static_method_name(module_prefix, cid, class_name, &sm.name);
            // Either array: beside a user rest parameter the synthesized
            // `arguments` slot comes last and is no rest itself.
            let has_rest = sm
                .params
                .iter()
                .any(|p| p.is_rest || p.arguments_object.is_some());
            // For static generator/async methods the raw param_count over-counts
            // (`static *gen(a, b = 1,).length === 1`, not 2). (Test262
            // *-method-static dflt-params-trailing-comma / -length.)
            let spec_length = expected_argument_count(&sm.params);
            static_method_triples.push((
                cid,
                sm.name.clone(),
                llvm_name,
                sm.params.len() as u32,
                has_rest,
                spec_length,
                sm.id,
                sm.params
                    .iter()
                    .any(|p| p.is_rest && p.arguments_object.is_none()),
                sm.params.iter().any(|p| p.arguments_object.is_some()),
            ));
        }
        // A computed-name static method is a ClassBody static method too: its
        // own function object runs the same closure-convention entry. Its
        // key (and so its `name`) exists only when the class definition
        // evaluates, which registers the entry with it
        // (`js_register_class_computed_method`).
        for member in class
            .computed_members
            .iter()
            .filter(|m| m.is_static && matches!(m.kind, perry_hir::ClassComputedMemberKind::Method))
            // A plain-named one registers its declaration's entry (above).
            .filter(|m| m.declared_static_method().is_none())
        {
            let f = &member.function;
            let spec_length = expected_argument_count(&f.params);
            computed_static_entries.push(StaticMethodEntry {
                cid,
                llvm_name: scoped_static_method_name(module_prefix, cid, class_name, &f.name),
                param_count: f.params.len() as u32,
                spec_length,
                has_user_rest: f
                    .params
                    .iter()
                    .any(|p| p.is_rest && p.arguments_object.is_none()),
                has_synth_args: f.params.iter().any(|p| p.arguments_object.is_some()),
                home: fresh_class_templates.contains(class_name),
                instance_captures: false,
                captures_only: false,
                generator_owner: super::helpers::body_needs_explicit_method_owner(
                    &f.body,
                    fresh_class_templates.contains(class_name),
                ),
                kind: perry_hir::fn_proto::FnProtoKind::of_function(hir_module, f),
            });
        }
        // #1787: the standalone constructor `<prefix>__<class>_constructor`
        // (emitted unconditionally in `artifacts.rs`). Its arity is the
        // constructor's full param list — user params plus the synthesized
        // `__perry_cap_<id>` capture params (`synthesize_class_captures`).
        // Class-expression templates with no own/synthesized constructor (no
        // captures) have arity 0 — the standalone ctor then just runs the
        // literal field initializers.
        // Wall 51: prefer the synthesized-ctor arity override (which walks the
        // ancestor chain for a no-own-ctor class with heritage, incl.
        // cross-module parents) so the registered `total_params` matches the
        // standalone ctor function actually emitted in `artifacts.rs`. Falls
        // back to the own-ctor param count for classes not in the map.
        let ctor_params = ctor_arity_overrides
            .get(class_name)
            .copied()
            .unwrap_or_else(|| {
                class
                    .constructor
                    .as_ref()
                    .map(|c| c.params.len() as u32)
                    .unwrap_or(0)
            });
        let ctor_symbol = crate::symbol_names::constructor(module_prefix, class_name);
        // The trailing-array layout of the emitted standalone ctor. A class with
        // no own ctor emits the `super(...args)` forwarder, which adopts the
        // nearest local ancestor ctor's params positionally and hands every slot
        // to that ctor unchanged, so it takes the same layout (#10484: a dynamic
        // `new Sub(x)` must put all args in the ancestor's `arguments` slot).
        let shape_params = constructor_layout_params(class, classes, ctor_params);
        // #wall3: the rest-param position (in USER params), registered with
        // the flags below.
        let ctor_rest_fixed = shape_params
            .and_then(|params| params.iter().position(|p| p.is_rest))
            .map_or(-1, |rest_idx| rest_idx as i64);
        let imported_parent = imported_parent_ctor(class, classes, imported_class_ctors)
            .map(|(_, ctor)| ctor)
            .filter(|ctor| ctor.param_count == ctor_params as usize);
        if let Some((ctor, fixed)) = imported_parent.and_then(|c| Some((c, c.fixed_params()?))) {
            let lists = (ctor.has_synthetic_arguments, ctor.has_rest);
            ctor_flag_regs.push((cid, lists.0, lists.1, fixed as i64));
        }
        // Record the ctor's trailing-param shape so the `super(...spread)`
        // apply path forwards the flat spread args and packs the trailing slot:
        // a synthesized `arguments` slot receives ALL args (from index 0), a
        // user rest param only the args from the rest position onward.
        {
            // `any`, not `last`: a class declared inside a function carries
            // synthesized `__perry_cap_*` params AFTER the `arguments` slot, so
            // reading only the final param missed every capturing class —
            // including every class in a compiled CommonJS module, whose
            // wrapper function is what they capture from (#10484).
            let ctor_has_synth = shape_params
                .map(|params| params.iter().any(|p| p.arguments_object.is_some()))
                .unwrap_or(false);
            let ctor_has_rest = shape_params
                .map(|params| {
                    params
                        .iter()
                        .any(|p| p.is_rest && p.arguments_object.is_none())
                })
                .unwrap_or(false);
            if ctor_has_synth || ctor_has_rest || ctor_rest_fixed >= 0 {
                ctor_flag_regs.push((cid, ctor_has_synth, ctor_has_rest, ctor_rest_fixed));
            }
        }
        // #5957: count the ctor's trailing `__perry_cap_*` signature params.
        // An arity-override (no own ctor) class is capture-free by the
        // synthesized-ctor invariant → 0; a function-nested class that captures
        // has its cap params appended by `synthesize_class_captures` and they
        // are reflected in `class.constructor` at codegen time.
        let ctor_sig_caps = class
            .constructor
            .as_ref()
            .map(|c| {
                c.params
                    .iter()
                    .filter(|p| perry_hir::cap_fields::is_cap_field_name(&p.name))
                    .count() as u32
            })
            .unwrap_or(0);
        if !super::literal_constructor::has_no_constructor(class) {
            ctor_triples.push((cid, ctor_symbol, ctor_params, ctor_sig_caps));
        }
    }
    let fresh_cids: std::collections::HashSet<u32> = fresh_class_templates
        .iter()
        .filter_map(|name| class_ids.get(name).copied())
        .collect();
    // Each per-evaluation template's own record, its template cell
    // (`fresh_class_templates::template_cell_global`). Every class object of
    // the template names it (its first own key), so the runtime paths that
    // start from one find it there.
    let mut fresh_cells: Vec<(u32, usize)> = fresh_class_templates
        .iter()
        .filter_map(|name| {
            let cid = *class_ids.get(name)?;
            let words =
                super::fresh_class_templates::template_cell_words(classes.get(name).copied());
            Some((cid, words))
        })
        .collect();
    fresh_cells.sort_unstable();
    fresh_cells.dedup_by_key(|cell| cell.0);
    for (cid, words) in fresh_cells {
        let global = super::fresh_class_templates::template_cell_global(cid);
        chunker.module().add_raw_global(format!(
            "@{global} = internal global [{words} x i64] [i64 {words}{}]",
            ", i64 0".repeat(words - 1)
        ));
    }
    method_triples.sort_unstable();
    let mut method_entries: Vec<StaticMethodEntry> = Vec::new();
    let mut method_metadata_names: Vec<(String, String, usize)> = Vec::new();
    for (
        cid,
        method_name,
        llvm_name,
        param_count,
        has_synth_args,
        has_rest,
        spec_length,
        definition_order,
    ) in method_triples
    {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        // The pre-intern pass before `emit_string_pool` ensured every
        // method name has a string pool entry; look it up here without
        // mutating the pool.
        let entry = match strings.lookup(&method_name) {
            Some(e) => e,
            None => continue,
        };
        let bytes_global = format!("@{}", entry.bytes_global);
        let len_str = entry.byte_len.to_string();
        // Each method's callable entry is the prototype shape's ConstFn fact.
        // Its selected function object retains the lexical class evaluation.
        let home = fresh_cids.contains(&cid);
        let entry_name = format!("{}__eclo", llvm_name);
        method_entries.push(StaticMethodEntry {
            cid,
            llvm_name: llvm_name.clone(),
            param_count,
            spec_length,
            has_user_rest: has_rest,
            has_synth_args,
            home: home && method_entries::source_needs_home(&local_classes, cid, definition_order),
            instance_captures: method_entries::source_reads_instance_captures(
                &local_classes,
                cid,
                definition_order,
            ),
            captures_only: method_entries::source_reads_captures_only(
                &local_classes,
                cid,
                definition_order,
            ),
            kind: method_entries::source_fn_proto_kind(
                hir_module,
                &local_classes,
                cid,
                definition_order,
            ),
            generator_owner: method_entries::source_needs_owner(
                &local_classes,
                cid,
                definition_order,
                home,
            ),
        });
        let bytes_i64 = blk.ptrtoint(&bytes_global, I64);
        if home && !entry.is_wtf8 {
            method_metadata_names.push((
                entry_name.clone(),
                entry.bytes_global.clone(),
                entry.byte_len,
            ));
        }
        // The record lists this method (same name lookup): its definition
        // order is the string member order, and its slot the spec length
        // when that fits.
        let recorded = records.contains_key(&cid);
        if !recorded {
            blk.call_void(
                "js_register_class_string_member_order",
                &[
                    (I64, &cid.to_string()),
                    (I64, &bytes_i64),
                    (I64, &len_str),
                    (I64, "0"),
                    (I64, &definition_order.to_string()),
                ],
            );
        }
        if !recorded || super::class_declarations::record_method_length(spec_length).is_none() {
            blk.call_void(
                "js_register_class_method_bind_length",
                &[
                    (I64, &cid.to_string()),
                    (I64, &bytes_i64),
                    (I64, &len_str),
                    (I64, &spec_length.to_string()),
                ],
            );
        }
    }
    // #1788: register static methods into CLASS_STATIC_METHODS so inherited
    // static methods (subclass extends a class-expression value) resolve at
    // runtime via the class_id parent-chain walk.
    static_method_triples.sort_unstable();
    for (
        cid,
        method_name,
        llvm_name,
        param_count,
        has_rest,
        spec_length,
        definition_order,
        has_user_rest,
        has_synth_args,
    ) in static_method_triples
    {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        let entry = match strings.lookup(&method_name) {
            Some(e) => e,
            None => continue,
        };
        let bytes_global = format!("@{}", entry.bytes_global);
        let len_str = entry.byte_len.to_string();
        let func_ref = format!("@{}", llvm_name);
        let func_i64 = blk.ptrtoint(&func_ref, I64);
        let bytes_i64 = blk.ptrtoint(&bytes_global, I64);
        let has_rest_str = if has_rest { "1" } else { "0" };
        blk.call_void(
            "js_register_class_static_method",
            &[
                (I64, &cid.to_string()),
                (I64, &bytes_i64),
                (I64, &len_str),
                (I64, &func_i64),
                (I64, &param_count.to_string()),
                (I64, has_rest_str),
            ],
        );
        blk.call_void(
            "js_register_class_string_member_order",
            &[
                (I64, &cid.to_string()),
                (I64, &bytes_i64),
                (I64, &len_str),
                (I64, "1"),
                (I64, &definition_order.to_string()),
            ],
        );
        // Record the default-aware spec `.length` for the static method so
        // `C.staticGen.length` reflects params-before-first-default rather than
        // the raw param count (which over-counts generator/async methods).
        blk.call_void(
            "js_register_class_static_method_bind_length",
            &[
                (I64, &cid.to_string()),
                (I64, &bytes_i64),
                (I64, &len_str),
                (I64, &spec_length.to_string()),
            ],
        );
        let (entry_ref, entry_info_ref) = emit_static_method_entry(
            &mut chunker,
            &StaticMethodEntry {
                cid,
                llvm_name: llvm_name.clone(),
                param_count,
                spec_length,
                has_user_rest,
                has_synth_args,
                home: fresh_cids.contains(&cid),
                instance_captures: false,
                captures_only: false,
                kind: method_entries::source_fn_proto_kind(
                    hir_module,
                    &local_classes,
                    cid,
                    definition_order,
                ),
                generator_owner: method_entries::source_needs_owner(
                    &local_classes,
                    cid,
                    definition_order,
                    fresh_cids.contains(&cid),
                ),
            },
        );
        let blk = chunker.current_block();
        // FN_HAS_NAME licenses a UTF-8 info view. A computed WTF-8 key
        // remains the closure's own name property, as before registration.
        if !entry.is_wtf8 {
            method_metadata_names.push((
                entry_ref.trim_start_matches('@').to_string(),
                entry.bytes_global.clone(),
                entry.byte_len,
            ));
        }
        let entry_i64 = blk.ptrtoint(&entry_info_ref, I64);
        blk.call_void(
            "js_register_class_static_method_entry",
            &[
                (I64, &cid.to_string()),
                (I64, &bytes_i64),
                (I64, &len_str),
                (I64, &entry_i64),
            ],
        );
    }
    computed_static_entries.sort_unstable_by(|a, b| a.llvm_name.cmp(&b.llvm_name));
    for e in &computed_static_entries {
        chunker.roll_if_full();
        let _ = emit_static_method_entry(&mut chunker, e);
    }
    // #1787: register each class's standalone constructor into
    // CLASS_CONSTRUCTORS. ptrtoint @symbol both stores the function pointer
    // and keeps the constructor alive past dead-code elimination.
    ctor_triples.sort_unstable();
    for (cid, ctor_symbol, ctor_params, ctor_sig_caps) in ctor_triples {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        let func_ref = format!("@{}", ctor_symbol);
        let func_i64 = blk.ptrtoint(&func_ref, I64);
        blk.call_void(
            "js_register_class_constructor",
            &[
                (I64, &cid.to_string()),
                (I64, &func_i64),
                (I64, &ctor_params.to_string()),
                (I64, &ctor_sig_caps.to_string()),
            ],
        );
    }
    // Register ctor synth/rest flags so `super(...spread)` packs the parent
    // ctor's trailing `arguments` / rest slot correctly.
    ctor_flag_regs.sort_unstable();
    for (cid, has_synth, has_rest, rest_fixed) in ctor_flag_regs {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        blk.call_void(
            "js_register_class_constructor_flags",
            &[
                (I64, &cid.to_string()),
                (I64, if has_synth { "1" } else { "0" }),
                (I64, if has_rest { "1" } else { "0" }),
                (I64, &rest_fixed.to_string()),
            ],
        );
    }

    // Refs #618 / #420: register every class id, including method-less marker
    // classes. Class metadata and flagged prototype references use this
    // registration; constructor values are their function objects, independent
    // of any numerically equal INT32 word.
    {
        let mut all_class_ids: Vec<u32> = Vec::new();
        // Also collect `(cid, name)` pairs so we can mirror Perry's
        // user-visible class name into the runtime — V8 reads it back as
        // `metatype.name` (#1021 NestJS module token factory).
        let mut named_classes: Vec<(u32, String)> = Vec::new();
        for (class_name, class) in classes.iter() {
            if *class_name != class.name {
                continue;
            }
            let cid = match class_ids.get(class_name).copied() {
                Some(c) if c != 0 => c,
                _ => continue,
            };
            all_class_ids.push(cid);
            // date-fns / drizzle / lodash plain-object duck-checks need
            // `({ x: 1 }).constructor === Object` to hold. The HIR
            // synthesizes an `__AnonShape_<hash>` class per literal
            // shape; mark each such class id so the runtime
            // `js_object_get_field_by_name` resolves `.constructor` to
            // the global `Object` constructor instead of the synthetic
            // class ref.
            // Anon-shape ids are registered BEFORE the class ShapeIds are
            // minted (#11420, above the keys loop), not here.
            if !class_name.starts_with("__AnonShape_") {
                named_classes.push((cid, class_name.clone()));
            }
        }
        all_class_ids.sort_unstable();
        all_class_ids.dedup();
        for cid in all_class_ids {
            // A record registers its class id (R-CLASS-RECORD-STATIC).
            if records.contains_key(&cid) {
                continue;
            }
            chunker.roll_if_full();
            let blk = chunker.current_block();
            blk.call_void(
                "js_register_class_id",
                &[(crate::types::I32, &cid.to_string())],
            );
        }
        // (Class-name registration uses pre-allocated string constants — see
        // `named_class_name_constants` below.) Drop the named_classes
        // collection here since the pre-computed list is what we'll emit.
        let _ = named_classes;
    }
    // Mirror class names into the runtime so the V8 bridge can surface them
    // as `metatype.name`. Strings were pre-allocated above before `init_fn`
    // borrowed `llmod`. (#1021 NestJS.)
    for (cid, const_name, byte_len) in &named_class_name_constants {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        let const_ref = format!("@{}", const_name);
        blk.call_void(
            "js_register_class_name",
            &[
                (crate::types::I32, &cid.to_string()),
                (crate::types::PTR, &const_ref),
                (crate::types::I32, &byte_len.to_string()),
            ],
        );
    }
    // #9413: mirror each class's retained source text into the runtime so
    // `Function.prototype.toString` on a constructor function object answers
    // with the class source. Same shape, and the same
    // output-kind spelling choice, as the function-source loop above (#11501:
    // an executable lends its rodata instead of copying every class body).
    for (cid, source) in &class_source_constants {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        let const_ref = format!("@{}", source.global);
        blk.call_void(
            register_class_source_fn,
            &[
                (crate::types::I32, &cid.to_string()),
                (crate::types::PTR, &const_ref),
                (crate::types::I32, &source.byte_len.to_string()),
            ],
        );
    }
    // Class refs are immediate values, not heap Function objects. Register
    // each constructor's visible arity so the field-get path can reify the
    // Function-compatible own `length` property.
    let mut class_lengths: Vec<(u32, u32)> = classes
        .iter()
        .filter(|(class_name, class)| *class_name == &class.name && class.id != 0)
        .filter_map(|(class_name, class)| {
            let cid = class_ids.get(class_name).copied()?;
            Some((cid, super::class_declarations::class_spec_length(class)))
        })
        .collect();
    class_lengths.sort_unstable_by_key(|(cid, _)| *cid);
    class_lengths.dedup_by_key(|(cid, _)| *cid);
    for (cid, length) in class_lengths {
        // The record carries this length.
        if records.get(&cid) == Some(&length) {
            continue;
        }
        chunker.roll_if_full();
        chunker.current_block().call_void(
            "js_register_class_length",
            &[
                (crate::types::I32, &cid.to_string()),
                (crate::types::I32, &length.to_string()),
            ],
        );
    }

    // Refs #486 (hono logger middleware): also register every class
    // getter in the runtime VTABLE_REGISTRY. Without this, cross-module
    // `obj.prop` reads (where `obj` is statically typed `any` so the
    // codegen has no static dispatch info) fall through `js_get_object_field_by_name`
    // past the `vtable.getters.get(prop)` lookup at value.rs:2268 — the
    // map is always empty — and into the field-by-name dispatcher,
    // which returns `undefined` for properties that exist only as
    // getters. Hono's `Context.get req()` is the canonical breakage:
    // the logger middleware reads `c.req.url` from a JS-bundled hono
    // dist via `compilePackages`, and pre-fix `c.req` always returned
    // `undefined`.
    // (class_id, prop_name, llvm_symbol, is_static) — static accessors register
    // onto the class constructor (CLASS_STATIC_ACCESSORS), not the instance vtable.
    let mut getter_pairs: Vec<(u32, String, String, bool, u32)> = Vec::new();
    for &(cid, class) in &local_classes {
        let class_name = &class.name;
        for (prop, getter_fn) in &class.getters {
            // The local-emit path at codegen.rs:1858 prepends `__get_`
            // to the HIR-assigned getter name (`get_<prop>`), giving
            // the LLVM symbol `perry_method_<modprefix>__<class>__<encode_identifier(__get_get_<prop>)>`.
            // Use the same mangling here so the registered func_ptr
            // matches the actual emitted body.
            let is_static = class.static_accessor_fn_ids.contains(&getter_fn.id);
            // Static accessors are emitted via compile_static_method (no-this
            // ABI) under a `perry_static_…` symbol keyed on `__get_<prop>`;
            // instance accessors via compile_method under `perry_method_…`.
            let llvm_name = if is_static {
                super::helpers::scoped_static_method_name(
                    module_prefix,
                    cid,
                    class_name,
                    &format!("__get_{}", prop),
                )
            } else {
                let inner = format!("__get_{}", getter_fn.name);
                crate::symbol_names::method(module_prefix, class_name, &inner)
            };
            getter_pairs.push((cid, prop.clone(), llvm_name, is_static, getter_fn.id));
        }
    }
    getter_pairs.sort_unstable();
    for (cid, prop_name, llvm_name, is_static, definition_order) in getter_pairs {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        let entry = match strings.lookup(&prop_name) {
            Some(e) => e,
            None => continue,
        };
        let bytes_global = format!("@{}", entry.bytes_global);
        let len_str = entry.byte_len.to_string();
        let bytes_i64 = blk.ptrtoint(&bytes_global, I64);
        // An instance getter is a member of its class's declaration constant.
        if is_static {
            let func_i64 = blk.ptrtoint(&format!("@{}", llvm_name), I64);
            blk.call_void(
                "js_register_class_static_getter",
                &[
                    (I64, &cid.to_string()),
                    (I64, &bytes_i64),
                    (I64, &len_str),
                    (I64, &func_i64),
                ],
            );
        }
        blk.call_void(
            "js_register_class_string_member_order",
            &[
                (I64, &cid.to_string()),
                (I64, &bytes_i64),
                (I64, &len_str),
                (I64, if is_static { "1" } else { "0" }),
                (I64, &definition_order.to_string()),
            ],
        );
    }

    // Refs #486 (hono): parallel registration for class setters. Without
    // this, `c.res = response` (where `c` is `any`-typed) bypasses hono
    // Context's `set res(_res) { …; this.finalized = true; }` and writes
    // directly to a regular field slot. `this.finalized = true` never
    // executes, hono-base sees `c.finalized = false` and throws "Context
    // is not finalized" on every request through compose. Mirror's the
    // getter-pairs loop above; emission mangling matches the
    // setter-method-emission path at codegen.rs:2041 (renamed.name =
    // "__set_<prop>" → LLVM symbol perry_method_<mp>__<class>____set_<f.name>).
    // (cid, prop, llvm_name, is_static, spec_length). `spec_length` is the
    // ECMAScript-visible `.length` of the setter function value read via
    // `Object.getOwnPropertyDescriptor(proto, prop).set` — leading formal
    // params before the first default/rest. A setter always has one formal
    // param, but `set m(x = 42)` has `.length === 0` (test262
    // class/setter-length-dflt): without a per-func-ptr length registration
    // the runtime fell back to the setter's ABI arity (1), over-counting the
    // defaulted param.
    let mut setter_pairs: Vec<(u32, String, String, bool, u32, u32)> = Vec::new();
    for &(cid, class) in &local_classes {
        let class_name = &class.name;
        for (prop, setter_fn) in &class.setters {
            let is_static = class.static_accessor_fn_ids.contains(&setter_fn.id);
            let llvm_name = if is_static {
                super::helpers::scoped_static_method_name(
                    module_prefix,
                    cid,
                    class_name,
                    &format!("__set_{}", prop),
                )
            } else {
                let inner = format!("__set_{}", setter_fn.name);
                crate::symbol_names::method(module_prefix, class_name, &inner)
            };
            let spec_length = expected_argument_count(&setter_fn.params);
            setter_pairs.push((
                cid,
                prop.clone(),
                llvm_name,
                is_static,
                spec_length,
                setter_fn.id,
            ));
        }
    }
    setter_pairs.sort_unstable();
    for (cid, prop_name, llvm_name, is_static, spec_length, definition_order) in setter_pairs {
        chunker.roll_if_full();
        let blk = chunker.current_block();
        let entry = match strings.lookup(&prop_name) {
            Some(e) => e,
            None => continue,
        };
        let bytes_global = format!("@{}", entry.bytes_global);
        let len_str = entry.byte_len.to_string();
        let bytes_i64 = blk.ptrtoint(&bytes_global, I64);
        // An instance setter is a member of its class's declaration constant;
        // a static one registers with its spec `.length`, so
        // `Object.getOwnPropertyDescriptor(C, prop).set.length` reports the
        // default-aware count instead of the raw ABI arity.
        if is_static {
            let func_i64 = blk.ptrtoint(&format!("@{}", llvm_name), I64);
            blk.call_void(
                "js_register_class_static_setter",
                &[
                    (I64, &cid.to_string()),
                    (I64, &bytes_i64),
                    (I64, &len_str),
                    (I64, &func_i64),
                    (I32, &spec_length.to_string()),
                ],
            );
        }
        blk.call_void(
            "js_register_class_string_member_order",
            &[
                (I64, &cid.to_string()),
                (I64, &bytes_i64),
                (I64, &len_str),
                (I64, if is_static { "1" } else { "0" }),
                (I64, &definition_order.to_string()),
            ],
        );
    }

    // Final class records follow all class/prototype registrations. They
    // coexist with the ordinary allocation ids and never feed header images.
    if super::static_constfn::has_final_shapes() {
        let defined_classes: HashMap<_, _> = module_classes
            .iter()
            .filter_map(|class| class_ids.get(&class.name).map(|cid| (*cid, class)))
            .collect();
        let class_ids_by_keys_name = super::static_shape_ids::ClassIdsByKeysName::new(class_ids);
        for entry in class_keys_init_data {
            let birth = super::static_shape_ids::class_birth(
                module_prefix,
                entry,
                class_header_image_inits,
                class_birth_reps,
                &class_ids_by_keys_name,
            );
            let Some(ordinary) = birth.shape else {
                continue;
            };
            let Some(class) = defined_classes.get(&birth.class_id).copied() else {
                continue;
            };
            let Ok(shape) = super::static_constfn_class::class_final(
                strings.names(),
                class,
                classes,
                ordinary.rep,
                birth.class_id,
            ) else {
                continue;
            };
            if shape.keys != ordinary.keys
                || shape.live != ordinary.live
                || shape.proto != ordinary.proto
            {
                continue;
            }
            let Some(id) = super::static_shape_ids::static_final_shape_identity(&shape) else {
                continue;
            };
            chunker.roll_if_full();
            let blk = chunker.current_block();
            // Registration calls above can collect; load the canonical keys
            // afresh from their registered root immediately before the mint.
            let keys_value = blk.load(DOUBLE, &format!("@{}", entry.0));
            let keys = crate::expr::unbox_to_i64(blk, &keys_value);
            blk.call(
                I32,
                "js_object_final_layout_for_class_keys_static_constfn",
                &[
                    (I64, &keys),
                    (I32, &shape.key_count.to_string()),
                    (I32, &shape.live.to_string()),
                    (I32, &birth.class_id.to_string()),
                    (
                        PTR,
                        &format!("@{}", crate::layout_ordinals::request_symbol(id)),
                    ),
                    (I64, &shape.rep.to_string()),
                    (
                        PTR,
                        &format!(
                            "@{}",
                            super::static_constfn::entries_symbol(module_prefix, id)
                        ),
                    ),
                    (I32, &shape.constfn.len().to_string()),
                ],
            );
        }
    }

    // Completed private contents (#11791, `static_private_class`): minted by
    // facts under their static ids after every class/prototype registration,
    // before any instance can reach them.
    if super::static_shape_ids::has_static_final_shapes() {
        let defined_classes: HashMap<_, _> = module_classes
            .iter()
            .filter_map(|class| class_ids.get(&class.name).map(|cid| (*cid, class)))
            .collect();
        let class_ids_by_keys_name = super::static_shape_ids::ClassIdsByKeysName::new(class_ids);
        for entry in class_keys_init_data {
            let birth = super::static_shape_ids::class_birth(
                module_prefix,
                entry,
                class_header_image_inits,
                class_birth_reps,
                &class_ids_by_keys_name,
            );
            let Some(ordinary) = birth.shape else {
                continue;
            };
            let Some(class) = defined_classes.get(&birth.class_id).copied() else {
                continue;
            };
            let Some(shape) =
                super::static_private_class::private_final(class, classes, &ordinary, &|name| {
                    super::static_private_class::element_class_id_in(classes, class_ids, name)
                })
            else {
                continue;
            };
            let Some(id) = super::static_shape_ids::static_final_shape_identity(&shape) else {
                continue;
            };
            super::static_private_class::emit_final_constants(
                chunker.module(),
                module_prefix,
                &shape,
                id,
            );
            let symbol = super::static_private_class::final_symbol(module_prefix, id);
            let private_ptr = if shape.private.is_empty() {
                "null".to_string()
            } else {
                format!("@{symbol}_keys")
            };
            let brands_ptr = if shape.brands.is_empty() {
                "null".to_string()
            } else {
                format!("@{symbol}_brands")
            };
            chunker.roll_if_full();
            let blk = chunker.current_block();
            // Registration calls above can collect; load the canonical keys
            // afresh from their registered root immediately before the mint.
            let keys_value = blk.load(DOUBLE, &format!("@{}", entry.0));
            let keys = crate::expr::unbox_to_i64(blk, &keys_value);
            blk.call(
                I32,
                "js_object_final_layout_for_class_keys_static_private",
                &[
                    (I64, &keys),
                    (I32, &shape.key_count.to_string()),
                    (I32, &shape.live.to_string()),
                    (I32, &birth.class_id.to_string()),
                    (
                        PTR,
                        &format!("@{}", crate::layout_ordinals::request_symbol(id)),
                    ),
                    (I64, &shape.rep.to_string()),
                    (PTR, &private_ptr),
                    (I32, &shape.private.len().to_string()),
                    (PTR, &brands_ptr),
                    (I32, &shape.brands.len().to_string()),
                ],
            );
        }
    }

    for e in &method_entries {
        emit_class_method_entry(&mut chunker, e);
    }
    method_entries::emit_computed_method_entries(
        &mut chunker,
        hir_module,
        &local_classes,
        &fresh_cids,
        module_prefix,
    );
    module_roots.emit(&mut chunker);
    let prepare_chunks = chunker.finish();
    for (body, global, byte_len) in method_metadata_names {
        llmod.note_fn_info(&body, |f| {
            f.name = Some(crate::fn_info::RetainedName {
                global,
                byte_len,
                image: false,
            })
        });
    }
    record_fn_info_facts(
        llmod,
        strings.names(),
        FnInfoFactSources {
            closure_rest_params,
            closure_arities,
            closure_lengths,
            closure_arrow_functions,
            trusted_box_closures,
            versioned_loop_callbacks,
            user_fn_wrapper_rest,
            closure_synthetic_arguments,
            user_fn_wrapper_synthetic_arguments,
            closure_rest_and_arguments,
            user_fn_wrapper_rest_and_arguments,
            user_fn_wrapper_arity,
            user_fn_wrapper_length,
            user_fn_wrapper_strict,
        },
    );
    // A cyclic importer can call a hoisted function before this module body,
    // and that function may create a class instance or write a module `var`.
    // Everything compiled code relies on without a check is therefore
    // prepared here, before any dependency body, once per arena: literal
    // strings, function info, the records, shapes and members of every class,
    // and the GC roots of the module's globals. None of it evaluates user
    // code. Workers can enter __init_body directly, so the body also reaches
    // this guarded preparation without allocating a second pool.
    let prepare_name = format!("__perry_prepare_literals_{}", module_prefix);
    let prepared = format!("__perry_literals_ready_{}", module_prefix);
    if llmod.program_has_worker {
        llmod.add_internal_thread_local_global(&prepared, I8, "0");
    } else {
        llmod.add_internal_global(&prepared, I8, "0");
    }
    let prepare_fn = llmod.define_function(&prepare_name, VOID, vec![]);
    prepare_fn.startup = true;
    prepare_fn.create_block("entry");
    prepare_fn.create_block("prepare");
    prepare_fn.create_block("done");
    let prepare_label = prepare_fn.block_mut(1).unwrap().label.clone();
    let done_label = prepare_fn.block_mut(2).unwrap().label.clone();
    let blk = prepare_fn.block_mut(0).unwrap();
    let ready = blk.load(I8, &format!("@{}", prepared));
    let ready = blk.icmp_ne(I8, &ready, "0");
    blk.cond_br(&ready, &done_label, &prepare_label);
    let blk = prepare_fn.block_mut(1).unwrap();
    blk.call_void(&agent_strings_name, &[]);
    for cname in &prepare_chunks {
        blk.call_void(cname, &[]);
    }
    // 16.2.1.7.3.1 InitializeEnvironment: a function declaration is
    // instantiated and its binding initialized before any module is
    // evaluated. The bindings that have storage are stored here, with the
    // value a read of the function gives (`Expr::FuncRef`).
    let mut linked: Vec<_> = strings.link_function_bindings.iter().collect();
    linked.sort_by_key(|(local, _)| **local);
    for (_, (_, global, wrapper)) in linked {
        let info = blk.fn_info_ref(wrapper);
        let closure = blk.call(I64, "js_closure_alloc_singleton", &[(PTR, &info)]);
        let value = crate::expr::nanbox_pointer_inline_pub(blk, &closure);
        crate::expr::emit_root_nanbox_store_on_block(blk, &value, &format!("@{global}"));
    }
    blk.store(I8, "1", &format!("@{}", prepared));
    blk.br(&done_label);
    prepare_fn.block_mut(2).unwrap().ret_void();

    let init_name = format!("__perry_init_strings_{}", module_prefix);
    let init_fn = llmod.define_function(&init_name, VOID, vec![]);
    init_fn.startup = true;
    init_fn.create_block("entry");
    let blk = init_fn.block_mut(0).unwrap();
    blk.call_void(&prepare_name, &[]);
    // CALLLOC1: a `--debug-symbols` build reads `.stack` source lines from
    // its DWARF line table; installing the reader here is what links it, so a
    // default build carries none of it.
    if strings.debug_locations_enabled() && super::helpers::error_frames_walked() {
        blk.call_void("js_debug_lines_install", &[]);
    }
    blk.ret_void();
    if image_literals {
        image_uses::fold(llmod, strings);
    }
}

#[path = "fn_info_facts.rs"]
mod fn_info_facts;
use fn_info_facts::{FnInfoFactSources, record_fn_info_facts};

#[path = "module_roots.rs"]
mod module_roots;
pub(super) use module_roots::ModuleRoots;

#[cfg(test)]
#[path = "class_name_registration_tests.rs"]
mod class_name_registration_tests;

#[path = "method_entries.rs"]
pub(super) mod method_entries;
use method_entries::{StaticMethodEntry, emit_class_method_entry, emit_static_method_entry};
