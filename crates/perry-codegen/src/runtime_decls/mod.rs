//! Runtime function signature registry.
//!
//! These declare the FFI ABI for functions exported by `libperry_runtime.a`.
//! Phase 1 only needs a tiny subset — enough to print a number — so we start
//! with six entries. Each later phase adds what it needs; the goal is to
//! avoid declaring unused runtime symbols, which would force the linker to
//! pull in the whole runtime even for a trivial test.
//!
//! Signatures MUST match `perry-runtime/src/value.rs` and friends byte-for-byte.
//! Mismatch is silent and deadly — the generated code calls the function and
//! gets garbage back (see anvil README §48 bug hunt).

use crate::module::LlModule;
use crate::types::{DOUBLE, F32, I1, I8, I16, I32, I64, PTR, VOID};

mod arrays;
mod objects;
mod stdlib_ffi;
mod stdlib_ffi_part2;
mod strings;
mod strings_part2;

pub use arrays::declare_phase_b_arrays;
pub use objects::declare_phase_b_objects;
pub use stdlib_ffi::declare_stdlib_ffi;
pub(crate) use stdlib_ffi_part2::declare_stdlib_ffi_part2;
pub use strings::declare_phase_b_strings;

#[cfg(test)]
mod segview_decls_tests;
pub(crate) use strings_part2::declare_phase_b_strings_part2;

/// Declare the minimum set of runtime functions needed by Phase 1
/// (`console.log(42)`):
/// - `js_console_log_dynamic(double)` — prints any NaN-boxed value
/// - `js_nanbox_string(i64) -> double` — wraps a raw string handle
/// - `js_nanbox_get_pointer(double) -> i64` — unwraps a NaN-boxed pointer
/// - `js_string_from_bytes(ptr, i32) -> i64` — interns a UTF-8 string
/// - `js_is_truthy(double) -> i32` — JS-ish truthiness test
/// - `js_gc_init()` — runtime bootstrap, called once at start of `main`
pub fn declare_phase1(module: &mut LlModule) {
    // GC / runtime bootstrap.
    module.declare_function("js_gc_init_with_layouts", VOID, &[PTR]);
    // `PERRY_STORE_CENSUS` builds only (`expr/store_census.rs`).
    module.declare_function("perry_store_census_arm", VOID, &[]);
    // DECISIONS 217 prototype-pollution guard (`expr/proto_key_guard.rs`).
    module.declare_function("js_proto_key_guard_arm", VOID, &[]);
    module.declare_function("js_process_note_foreign_code", VOID, &[]);
    // `set_program_growing_strings_off`.
    module.declare_function("js_growing_strings_off", VOID, &[]);
    module.declare_function("js_proto_key_guard", VOID, &[DOUBLE]);
    // The built-in-member write guard (`expr/builtin_write_guard.rs`).
    module.declare_function("js_builtin_write_guard_arm", VOID, &[PTR, I64]);
    module.declare_function("js_builtin_write_check", VOID, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_typed_feedback_maybe_dump_trace", VOID, &[]);
    // Executable entry metadata: generated `main` seeds the source module path
    // before any module init can observe `process.argv`.
    module.declare_function("js_set_process_entry_path", VOID, &[PTR, I32]);
    // The C `main`'s argc/argv, which Rust's std cannot see on musl.
    module.declare_function("js_set_process_args", VOID, &[I32, PTR]);
    // Handle-method dispatcher wiring (issue #86). Stdlib provides the
    // real impl; when only runtime is linked, it's a no-op stub.
    module.declare_function("js_stdlib_init_dispatch", VOID, &[]);
    // #1178 — App Group suite-name registration. The CLI bakes
    // `[ios] app_group` from perry.toml into the entry module's `main`
    // prelude as a single call to `perry_app_group_init(ptr, len)` so
    // the iOS/macOS UserDefaults(suiteName:) FFI can resolve it
    // without re-reading the manifest. Declared unconditionally because
    // the runtime always provides the symbol; main only emits the call
    // when `app_metadata.app_group` is `Some`.
    module.declare_function("perry_app_group_init", VOID, &[PTR, I32]);
    // Phase B: the embedded `perry.update` blob's startup entry point. Declared
    // unconditionally, like every other runtime symbol here — the CALL is what
    // `entry.rs` emits only for a configured project.
    module.declare_function("perry_update_notify_startup", VOID, &[PTR, I32]);
    // macOS asset-CWD fix: a macOS `.app` launched from Finder starts with
    // CWD=`/`, but the worker bundles assets into `Contents/Resources/`. The
    // `main` prelude calls this unconditionally; the runtime symbol no-ops on
    // non-macOS targets and on binaries that aren't inside an `.app` bundle.
    module.declare_function("perry_macos_bundle_chdir", VOID, &[]);
    // i18n runtime locale-row selection for `Expr::I18nString` sites whose
    // translations differ between locales: (comma-separated locale-list
    // StringHeader handle, default row index) -> resolved row index. Lazily
    // detects + matches the system locale on first call, cached after.
    module.declare_function("perry_i18n_locale_index_for", I32, &[I64, I32]);
    // i18n startup init, emitted once in the entry `main` prelude when the
    // project configures `[i18n]`: (locale-code ptr array, locale-code len
    // array, count, default row index). Registers the locale-code list for
    // the plural rules + format wrappers and eagerly resolves LOCALE_INDEX
    // from the system locale.
    module.declare_function("perry_i18n_init", VOID, &[PTR, PTR, I32, I32]);
    // `[i18n.currencies]` registration: comma-separated `locale=CODE`
    // pairs baked as a byte constant, passed as (ptr, len).
    module.declare_function("perry_i18n_set_currencies", VOID, &[PTR, I32]);
    // CLDR plural category selection for `t('key', { count })` sites whose
    // key carries `.one`/`.other`/… plural variants: (locale row index,
    // NaN-boxed count value) -> category (0=zero 1=one 2=two 3=few 4=many
    // 5=other).
    module.declare_function("perry_i18n_plural_category", I32, &[I32, DOUBLE]);
    // Canonical function metadata owner; ordinals live in JsFunctionInfo.
    module.declare_function("js_register_function_metadata", VOID, &[PTR, I32]);

    // Console.
    module.declare_function("js_console_log_dynamic", VOID, &[DOUBLE]);
    module.declare_function("js_console_log_number", VOID, &[DOUBLE]);
    // console.error / console.warn single-arg fast paths (#345). These
    // route the print to stderr / stdout-styled-as-warn respectively;
    // pre-fix the single-arg path always called js_console_log_dynamic
    // and silently lost the stream distinction.
    module.declare_function("js_console_error_dynamic", VOID, &[DOUBLE]);
    module.declare_function("js_console_error_number", VOID, &[DOUBLE]);
    module.declare_function("js_console_warn_dynamic", VOID, &[DOUBLE]);
    module.declare_function("js_console_warn_number", VOID, &[DOUBLE]);
    // console.dir(value, options) — honors options.depth (#1199).
    module.declare_function("js_console_dir_with_options", VOID, &[DOUBLE, DOUBLE]);
    // console[dynamicKey] — resolve a console method by runtime key string to
    // the bound native closure (the `console[m](...)` computed-member form).
    module.declare_function("js_console_method_by_value", DOUBLE, &[DOUBLE]);

    // NaN-boxing wrappers (bridge between raw handles and NaN-boxed doubles).
    module.declare_function("js_nanbox_string", DOUBLE, &[I64]);
    module.declare_function("js_string_value_of", DOUBLE, &[I64]);
    module.declare_function("js_nanbox_pointer", DOUBLE, &[I64]);
    module.declare_function("js_nanbox_get_pointer", I64, &[DOUBLE]);
    module.declare_function(
        "js_native_handle_new_owned",
        DOUBLE,
        &[I64, I64, I32, I32, PTR, PTR, I64],
    );
    module.declare_function(
        "js_native_handle_new_borrowed",
        DOUBLE,
        &[I64, I64, I32, I32, PTR, I64],
    );
    module.declare_function(
        "js_native_handle_unwrap",
        I64,
        &[DOUBLE, I64, I32, I32, I32],
    );

    module.declare_function("js_native_object_handle", DOUBLE, &[I64, I64, PTR, I64]);
    module.declare_function("js_native_object_address", I64, &[DOUBLE, I64, I32]);
    module.declare_function("js_native_number_array_data", I64, &[DOUBLE, I32, I32]);
    module.declare_function("js_native_number_array_length", I32, &[DOUBLE]);

    // Strings (enough to produce string literals for later phases).
    module.declare_function("js_string_from_bytes", I64, &[PTR, I32]);
    module.declare_function("js_string_from_wtf8_bytes", I64, &[PTR, I32]);
    // S3b: a pooled literal short enough to be a key is minted as the atom of
    // its text (`string/intern.rs::js_string_pool_atom`): bytes, len, FNV-1a
    // hash, is_wtf8.
    module.declare_function("js_string_pool_atom", I64, &[PTR, I32, I64, I32]);

    // Type checks.
    module.declare_function("js_is_truthy", I32, &[DOUBLE]);
    module.declare_function("js_native_abi_check_f64", DOUBLE, &[DOUBLE]);
    module.declare_function("js_native_abi_check_optional_f64", DOUBLE, &[DOUBLE]);
    module.declare_function("js_native_abi_bytes_result", DOUBLE, &[DOUBLE]);
    module.declare_function("js_native_abi_is_bytes_result", I32, &[DOUBLE]);
    module.declare_function(
        "js_native_abi_promise_rejects_error",
        VOID,
        &[DOUBLE, PTR, I64],
    );
    module.declare_function("js_typed_f64_arg_guard", I32, &[DOUBLE]);
    module.declare_function("js_typed_f64_arg_to_raw", DOUBLE, &[DOUBLE]);
    module.declare_function("js_typed_i32_arg_guard", I32, &[DOUBLE]);
    module.declare_function("js_typed_i32_arg_to_raw", I32, &[DOUBLE]);
    module.declare_function("js_typed_i1_arg_guard", I32, &[DOUBLE]);
    module.declare_function("js_typed_i1_arg_to_raw", I32, &[DOUBLE]);
    module.declare_function("js_typed_string_arg_guard", I32, &[DOUBLE]);
    module.declare_function("js_typed_string_arg_to_raw", I64, &[DOUBLE]);
    module.declare_function("js_param_type_guard", I32, &[DOUBLE, PTR, I32]);
    module.declare_function("js_native_abi_check_f32", F32, &[DOUBLE]);
    module.declare_function("js_native_abi_check_i8", I8, &[DOUBLE]);
    module.declare_function("js_native_abi_check_i16", I16, &[DOUBLE]);
    module.declare_function("js_native_abi_check_i32", I32, &[DOUBLE]);
    module.declare_function("js_native_abi_check_i64", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_check_u8", I8, &[DOUBLE]);
    module.declare_function("js_native_abi_check_u16", I16, &[DOUBLE]);
    module.declare_function("js_native_abi_check_u32", I32, &[DOUBLE]);
    module.declare_function("js_native_abi_check_u64", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_check_bigint_u64", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_check_bigint_i64", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_to_bigint_u64", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_to_bigint_i64", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_check_usize", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_check_isize", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_materialize_i64", DOUBLE, &[I64]);
    module.declare_function("js_native_abi_materialize_u64", DOUBLE, &[I64]);
    module.declare_function("js_native_abi_check_string_ptr", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_check_ptr", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_check_buffer_data_ptr", PTR, &[DOUBLE]);
    module.declare_function("js_native_abi_check_buffer_byte_len", I64, &[DOUBLE]);
    module.declare_function(
        "js_native_abi_check_nullable_buffer_data_ptr",
        PTR,
        &[DOUBLE],
    );
    module.declare_function(
        "js_native_abi_check_nullable_buffer_byte_len",
        I64,
        &[DOUBLE],
    );
    module.declare_function("js_native_declared_array", I64, &[DOUBLE]);
    module.declare_function("js_native_declared_array_data", PTR, &[I64]);
    module.declare_function("js_native_abi_check_promise", I64, &[DOUBLE]);
    module.declare_function("js_native_abi_check_pod_object", I64, &[DOUBLE]);

    // Phase 2.1: timing primitives.
    declare_phase2_1(module);
}

/// Declare every runtime function in `module` ([`declare_phase1`]), through the
/// table the compilation's modules share. The conditions are every switch the
/// `declare_*` functions read besides the target and the effect table.
pub(crate) fn install(module: &mut LlModule) {
    module.install_runtime_declarations(
        vec![
            crate::codegen::helpers::jscvt_enabled(),
            crate::verify_facts::dce_enabled(),
            crate::verify_facts::life_measure_on(),
            crate::verify_facts::enabled(),
            crate::expr::snap_env_site::census_compile(),
        ],
        declare_phase1,
    );
}

/// Phase 2.1 additions: just `js_date_now()` for in-program timing harnesses.
pub fn declare_phase2_1(module: &mut LlModule) {
    module.declare_function("js_date_now", DOUBLE, &[]);

    // Phase A additions go here too — separate function once they grow.
    declare_phase_a_strings(module);
}

/// Phase A additions: string literal hoisting needs the GC to treat module
/// globals holding string handles as permanent roots. `js_gc_register_global_root`
/// pushes the address into `GLOBAL_ROOTS` (`crates/perry-runtime/src/gc.rs:233`)
/// which the mark phase scans alongside the stack.
pub fn declare_phase_a_strings(module: &mut LlModule) {
    module.declare_function("js_gc_register_global_root", VOID, &[I64]);

    // Phase B (core types) additions live here too — split into a separate
    // function once they grow.
    declare_phase_b_strings(module);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A module that takes the shared table prints what one that declares
    /// every function itself prints: the same lines in the same order, for
    /// one unit and for a split module.
    #[test]
    fn the_shared_table_renders_like_the_modules_own_declarations() {
        use crate::types::{DOUBLE, I64};
        let render = |declare: fn(&mut LlModule)| {
            let mut module = LlModule::new("x86_64-unknown-linux-gnu");
            declare(&mut module);
            // Declared again by a lowering, and one only this module has.
            module.declare_function("js_string_concat", I64, &[I64, I64]);
            module.declare_function("only_here", DOUBLE, &[]);
            for name in ["a", "b"] {
                let f = module.define_function(name, DOUBLE, vec![]);
                let entry = f.create_block("entry");
                entry.call(I64, "js_string_concat", &[(I64, "0"), (I64, "0")]);
                entry.call(DOUBLE, "only_here", &[]);
                let r = entry.call(DOUBLE, "js_date_now", &[]);
                entry.ret(DOUBLE, &r);
            }
            assert!(module.is_declared("js_date_now") && !module.is_declared("nowhere"));
            (
                module.to_ir(),
                module.skeleton_ir(),
                module.render_codegen_units(2),
            )
        };
        let own = render(declare_phase1);
        assert!(own == render(install), "first use of the table");
        assert!(own == render(install), "second use of the table");
    }

    /// A lowering that introduces a new runtime call needs one test that
    /// reaches the DECLARATION, not just the HIR.
    ///
    /// #9859 emitted five `js_segments_view_*` calls whose symbols were never
    /// declared in the LLVM module: twelve HIR-level unit tests passed and the
    /// first real compile died at the in-process LLVM parse with `use of
    /// undefined value`. The arity half matters just as much and fails more
    /// quietly — a wrong arity PARSES and miscompiles, handing the runtime a
    /// garbage argument.
    ///
    /// `Expr::RegExp` lowers to `js_regexp_literal(site_key)`
    /// (`expr/regex_literal.rs`), so the declaration must be exactly
    /// one `i64` parameter returning `i64`.
    #[test]
    fn the_literal_site_regexp_entry_is_declared_with_its_exact_arity() {
        let mut module = crate::module::LlModule::new("arm64-apple-macosx");
        declare_phase_b_strings(&mut module);

        let line = module
            .declaration_lines()
            .find(|(name, _)| *name == "js_regexp_literal")
            .map(|(_, line)| line.to_string())
            .expect(
                "`Expr::RegExp` emits a call to `js_regexp_literal`; without a `declare` the \
                 module fails the in-process LLVM parse with `use of undefined value`, which no \
                 HIR-level test can see",
            );
        assert!(
            line.starts_with("declare i64 @js_regexp_literal(i64)"),
            "the site-keyed entry takes a descriptor address and returns a \
             RegExpHeader handle — a wrong arity parses and miscompiles instead of failing. Got: \
             {line}"
        );

        // The two-argument form stays, because every non-literal construction
        // (`new RegExp(str)`, `js_regexp_construct`, the runtime's own
        // callers) uses it and must never reach the site table.
        let plain = module
            .declaration_lines()
            .find(|(name, _)| *name == "js_regexp_new")
            .map(|(_, line)| line.to_string())
            .expect("the dynamic form must remain declared");
        assert!(
            plain.starts_with("declare i64 @js_regexp_new(i64, i64)"),
            "got: {plain}"
        );
    }

    /// `perry-ext-net` defines `js_ext_net_socket_on` as returning the handle
    /// (`i64`), and the checked-in wasm32 ABI table records that. Declaring it
    /// `void` is invisible on native targets, where the result register is
    /// simply ignored, but wasm requires every declaration to match its
    /// definition's type exactly, and `wasm-ld` rejects the mismatch when the
    /// objects are linked without LTO.
    #[test]
    fn net_socket_on_is_declared_with_the_return_type_the_runtime_defines() {
        let abi = include_str!("../wasm32/runtime_abi.tsv");
        let row: Vec<&str> = abi
            .lines()
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .find(|columns| columns.first() == Some(&"js_ext_net_socket_on"))
            .expect("js_ext_net_socket_on must stay in the wasm32 runtime ABI table");
        assert_eq!(row[1], "i64", "the runtime returns the socket handle");

        let mut module = crate::module::LlModule::new("wasm32-unknown-wasip2");
        declare_stdlib_ffi(&mut module);
        let declaration = module
            .declaration_lines()
            .find(|(name, _)| *name == "js_ext_net_socket_on")
            .map(|(_, line)| line.to_string())
            .expect("js_ext_net_socket_on must be declared");
        assert!(
            declaration.starts_with("declare i64 @js_ext_net_socket_on(i64, i64, i64)"),
            "the declaration must return the i64 the runtime defines. Got: {declaration}"
        );
    }
}
