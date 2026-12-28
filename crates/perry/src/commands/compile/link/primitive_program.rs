//! Which programs hold only primitives, so that a wasm link can leave out the
//! part of the runtime that works on objects.
//!
//! A program gets an object only from a runtime entry: compiled code names the
//! allocator, the literal helper or the builtin that returns one. The undefined
//! functions of the program's objects are therefore everything it can ask the
//! runtime for, and a program whose functions are all in [`PRIMITIVE_ENTRIES`]
//! never holds an object, a function value or an array of its own. Data symbols
//! (names, shape images) make no value and do not count.

use std::collections::BTreeSet;
use std::path::PathBuf;

/// The runtime entries that answer primitives with a primitive and call no
/// program code. Sorted. `perry_intrinsic_proto` answers an address that
/// compiled code only tests: whether the program changed a builtin prototype.
///
/// An entry that can throw is allowed: a program without `try` has no use for
/// the error object, and the runtime reports it and exits
/// (`perry-runtime`'s `object_value_doors`).
const PRIMITIVE_ENTRIES: &[&str] = &[
    "js_builtin_write_guard_arm",
    "js_console_args_alloc",
    "js_console_args_push",
    "js_console_debug_spread",
    "js_console_error_spread",
    "js_console_info_spread",
    "js_console_log_spread",
    "js_console_warn_spread",
    "js_date_now",
    "js_deferred_module_ready",
    "js_dynamic_add",
    "js_dynamic_div",
    "js_dynamic_mod",
    "js_dynamic_mul",
    "js_dynamic_neg",
    "js_dynamic_pos",
    "js_dynamic_string_or_number_add",
    "js_dynamic_sub",
    "js_gc_init_with_layouts",
    "js_gc_loop_safepoint",
    "js_gc_release_current_thread_collection_side_allocations",
    "js_gc_write_barriers_emitted",
    "js_get_global_core",
    "js_get_string_pointer_unified",
    "js_is_nan",
    "js_is_truthy",
    "js_jsvalue_equals",
    "js_jsvalue_loose_equals",
    "js_jsvalue_to_string_method_box",
    "js_loose_eq",
    "js_math_atan2",
    "js_math_cbrt",
    "js_math_cos",
    "js_math_exp",
    "js_math_hypot",
    "js_math_imul",
    "js_math_log",
    "js_math_max_n",
    "js_math_min_n",
    "js_math_pow",
    "js_math_random",
    "js_math_round",
    "js_math_sign",
    "js_math_sin",
    "js_math_tan",
    "js_math_trunc",
    "js_nanbox_string",
    "js_number_coerce",
    "js_number_from_value",
    "js_number_is_finite",
    "js_number_is_integer",
    "js_number_is_nan",
    "js_number_is_safe_integer",
    "js_number_mod",
    "js_number_to_exponential",
    "js_number_to_fixed",
    "js_number_to_precision",
    "js_number_to_string",
    "js_number_to_string_box",
    "js_numeric_step",
    "js_parse_float",
    "js_parse_int",
    "js_parse_int_value",
    "js_process_pending_exit_code",
    "js_process_run_exit_sequence",
    "js_process_run_finalization_exit",
    "js_proto_key_guard_arm",
    "js_realm_complete",
    "js_realm_family_phase",
    "js_realm_two_phase",
    "js_register_function_metadata",
    "js_rel_ge",
    "js_rel_gt",
    "js_rel_le",
    "js_rel_lt",
    "js_set_process_entry_path",
    "js_shadow_frame_enter",
    "js_shadow_frame_pop",
    "js_shadow_slot_bind",
    "js_shadow_slot_set",
    "js_shape_run_static_seed",
    "js_string_add_value",
    "js_string_addref_if_heap_string",
    "js_string_append",
    "js_string_append_chain",
    "js_string_append_known_heap",
    "js_string_append_short",
    "js_string_b_at0",
    "js_string_b_at1",
    "js_string_b_charAt0",
    "js_string_b_charAt1",
    "js_string_b_charCodeAt0",
    "js_string_b_charCodeAt1",
    "js_string_b_codePointAt0",
    "js_string_b_codePointAt1",
    "js_string_b_concat0",
    "js_string_b_concat1",
    "js_string_b_endsWith1",
    "js_string_b_endsWith2",
    "js_string_b_includes1",
    "js_string_b_includes2",
    "js_string_b_indexOf1",
    "js_string_b_indexOf2",
    "js_string_b_lastIndexOf1",
    "js_string_b_lastIndexOf2",
    "js_string_b_localeCompare1",
    "js_string_b_padEnd1",
    "js_string_b_padEnd2",
    "js_string_b_padStart1",
    "js_string_b_padStart2",
    "js_string_b_repeat1",
    "js_string_b_replace1",
    "js_string_b_replace2",
    "js_string_b_slice0",
    "js_string_b_slice1",
    "js_string_b_slice2",
    "js_string_b_startsWith1",
    "js_string_b_startsWith2",
    "js_string_b_substr1",
    "js_string_b_substr2",
    "js_string_b_substring0",
    "js_string_b_substring1",
    "js_string_b_substring2",
    "js_string_b_toLowerCase0",
    "js_string_b_toUpperCase0",
    "js_string_b_trim0",
    "js_string_b_trimEnd0",
    "js_string_b_trimStart0",
    "js_string_char_at",
    "js_string_char_code_at",
    "js_string_coerce",
    "js_string_coerce_box",
    "js_string_compare",
    "js_string_compare_value",
    "js_string_concat",
    "js_string_concat_box",
    "js_string_concat_chain",
    "js_string_concat_lit_value_box",
    "js_string_concat_parts",
    "js_string_concat_parts_2",
    "js_string_concat_parts_3",
    "js_string_concat_parts_4",
    "js_string_concat_parts_5",
    "js_string_concat_site_value",
    "js_string_concat_value",
    "js_string_concat_value_box",
    "js_string_ends_with",
    "js_string_equals",
    "js_string_equals_value",
    "js_string_from_bytes",
    "js_string_from_char_code",
    "js_string_from_code_point",
    "js_string_index_get_number",
    "js_string_index_of",
    "js_string_index_of_from",
    "js_string_is_well_formed",
    "js_string_last_index_of",
    "js_string_lend_pointer",
    "js_string_length",
    "js_string_locale_compare",
    "js_string_m_at0",
    "js_string_m_at1",
    "js_string_m_charAt0",
    "js_string_m_charAt1",
    "js_string_m_charCodeAt0",
    "js_string_m_charCodeAt1",
    "js_string_m_codePointAt0",
    "js_string_m_codePointAt1",
    "js_string_m_concat0",
    "js_string_m_concat1",
    "js_string_m_endsWith1",
    "js_string_m_endsWith2",
    "js_string_m_includes1",
    "js_string_m_includes2",
    "js_string_m_indexOf1",
    "js_string_m_indexOf2",
    "js_string_m_lastIndexOf1",
    "js_string_m_lastIndexOf2",
    "js_string_m_localeCompare1",
    "js_string_m_padEnd1",
    "js_string_m_padEnd2",
    "js_string_m_padStart1",
    "js_string_m_padStart2",
    "js_string_m_repeat1",
    "js_string_m_replace1",
    "js_string_m_replace2",
    "js_string_m_slice0",
    "js_string_m_slice1",
    "js_string_m_slice2",
    "js_string_m_startsWith1",
    "js_string_m_startsWith2",
    "js_string_m_substr1",
    "js_string_m_substr2",
    "js_string_m_substring0",
    "js_string_m_substring1",
    "js_string_m_substring2",
    "js_string_m_toLowerCase0",
    "js_string_m_toUpperCase0",
    "js_string_m_trim0",
    "js_string_m_trimEnd0",
    "js_string_m_trimStart0",
    "js_string_materialize_to_heap",
    "js_string_pad_end",
    "js_string_pad_start",
    "js_string_repeat",
    "js_string_slice",
    "js_string_starts_with",
    "js_string_substr",
    "js_string_substring",
    "js_string_to_lower_case",
    "js_string_to_upper_case",
    "js_string_trim",
    "js_string_trim_end",
    "js_string_trim_start",
    "js_string_value_of",
    "js_template_string_coerce_box",
    "js_to_numeric",
    "js_typed_feedback_maybe_dump_trace",
    "js_value_concat_string",
    "js_value_length_property_f64",
    "js_value_to_string_method_arg",
    "js_value_typeof",
    "js_wasm_eh_checkpoint_save",
    "js_wasm_eh_exit_uncaught",
    "js_wasm_eh_is_perry",
    "js_wasm_eh_pad_enter",
    "perry_array_iteration_init",
    "perry_intrinsic_proto",
];

/// The functions the program's objects ask for that [`PRIMITIVE_ENTRIES`] does not
/// allow, or `None` when an object cannot be read.
pub(super) fn object_entries(objects: &[PathBuf]) -> Option<BTreeSet<String>> {
    let mut asked = BTreeSet::new();
    let mut defined = BTreeSet::new();
    for path in objects {
        let bytes = std::fs::read(path).ok()?;
        for symbol in super::wasm_symbols::read(&bytes)? {
            if !symbol.function {
                continue;
            }
            let names = if symbol.undefined {
                &mut asked
            } else {
                &mut defined
            };
            names.insert(symbol.name.to_string());
        }
    }
    Some(
        asked
            .into_iter()
            .filter(|name| !defined.contains(name) && !is_primitive_entry(name))
            .collect(),
    )
}

fn is_primitive_entry(name: &str) -> bool {
    PRIMITIVE_ENTRIES.binary_search(&name).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entries_are_sorted() {
        assert!(PRIMITIVE_ENTRIES.is_sorted());
    }

    #[test]
    fn every_entry_is_one_compiled_code_can_name() {
        let abi = include_str!("../../../../../perry-codegen/src/wasm32/runtime_abi.tsv");
        let names: BTreeSet<&str> = abi
            .lines()
            .filter_map(|line| line.split('\t').next())
            .collect();
        for entry in PRIMITIVE_ENTRIES {
            assert!(names.contains(entry), "{entry} is no runtime entry");
        }
    }

    #[test]
    fn an_unreadable_object_proves_nothing() {
        assert_eq!(object_entries(&[PathBuf::from("does-not-exist.o")]), None);
    }
}
