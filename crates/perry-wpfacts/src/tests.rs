//! Unit tests: small programs lowered from source, facts checked directly.

mod absent_key;
mod abuf_len;
mod accessor_after_data_store;
mod accessor_keys;
mod accessor_layout_exit;
mod accessor_per_receiver;
mod accessor_reach;
mod accessor_receiver;
mod act_closed;
mod activation_paths;
mod als1;
mod annexb_accessors;
mod annexb_define_rule;
mod annexb_known_accessor;
mod annexb_method_value;
mod annexb_own_accessor;
mod any_key_builtin_read;
mod anykey_writes;
mod apply_positions;
mod arg_alias;
mod arg_write;
mod args_beside_rest;
mod args_birth;
mod args_fn;
mod args_key;
mod args_rep;
mod args_run;
mod args_spread_positions;
mod arguments_instances;
mod arguments_object;
mod arr_floor;
mod array_ctor;
mod array_elements;
mod array_helper_nodes;
mod array_holes;
mod array_index_store;
mod array_iteration;
mod array_length;
mod array_member_mixin;
mod array_named_keys;
mod array_noptr;
mod array_numeric;
mod array_record;
mod array_reps;
mod array_search;
mod array_to_string_join;
mod assert_call;
mod assign_index;
mod assign_inherited_setter;
mod assign_key;
mod assign_pairs;
mod assign_source_kinds;
mod assign_to_object;
mod async_resource_effects;
mod async_resume_sentinel;
mod at_most_once;
mod at_rest;
mod atomics_rw_decl;
mod audit1;
mod audit2;
mod await_site;
mod binding_write_gap;
mod birth_elements;
mod birth_proto;
mod birth_site;
mod body_activation;
mod body_identity;
mod body_packets;
mod bool_field_guard;
mod booleans;
mod born_iter;
mod bound_call_memo;
mod bound_class;
mod bound_in_summary;
mod bound_proto_chain;
mod box_chain;
pub(crate) mod box_computed_read;
mod boxed_primitive_methods;
mod buf_inherited;
mod bufeq_pointsto;
mod buffer_view_reads;
mod builtin_ctor_call;
mod builtin_fn_absent_member;
mod builtin_fn_identity;
mod builtin_fn_iteration;
mod builtin_fn_keys;
mod builtin_member_call;
mod builtin_members;
mod builtin_program_fields;
mod builtin_proto_value;
mod builtin_spread;
mod builtin_value_call;
mod cache_key_runs;
mod call_kinds;
mod call_shadow;
mod callback_origin;
mod callback_this_arg;
mod called_param_runs;
mod callee_effect_reads;
mod callee_site;
mod captured;
mod chw2_date_statics;
mod chw4_has_instance;
mod cjs_edge_loader;
mod cjs_require;
mod cjs_require_switch;
mod class_call_throws;
mod class_capture_forwarding;
mod class_lexical_binding;
mod class_statics;
mod closed_marker_load;
mod closed_methods;
mod closed_world;
mod closure_context;
mod clsanon1;
mod clsenv1;
mod code_unit_lanes;
mod collection_read;
mod collection_this;
mod collection_walk;
mod computed_delete_absent;
pub(crate) mod computed_key_members;
mod computed_method_key;
mod computed_table_fn;
mod const_arrays;
mod const_key_read;
mod const_key_set_store;
mod const_numbers;
mod constructed_functions;
mod copy_edge;
mod copy_len;
mod core_error_own;
mod create_exact;
mod create_props;
mod creq1;
mod crypto_chain_call;
mod cryptornd1;
mod ctor_observed;
mod ctor_return;
mod ctor_returns_object;
mod data_define_named;
mod dce_reach;
mod dead_arm;
mod dead_arm_call;
mod dead_copies;
mod dead_dynamic_import;
mod dead_fn;
mod dead_region;
mod declared_effects;
mod declared_getter_results;
mod decls;
mod default_params;
mod define_through_unknown;
mod defkey_proto;
pub(crate) mod delivery_boundaries;
mod delseed1;
mod desc_obj;
mod desckeyed;
pub(crate) mod described_holder_computed_read;
mod descriptor_reads;
mod destr;
mod diagnostics;
mod dv_kind_read;
mod dynamic_code;
mod dynamic_import;
mod dynamic_import_options;
mod dynimp_fallback;
mod e20g2_self_store;
mod e20g_global_name;
mod edgeget1;
mod ee_init;
mod eefacts1;
mod eefacts2;
mod eeproto1;
mod elem_guard;
mod elem_undef;
mod element_reads;
mod element_sites;
mod enum_define;
mod enum_member_type;
mod enum_read_after_delete;
mod env_run;
mod error_proto_data_keys;
mod error_to_string;
mod escape_roots;
mod escaped_active;
mod escaped_beside_top;
mod escaped_constructor;
mod escaped_contract_result;
mod escaped_fn_own_return;
mod escaped_method_this;
mod exit_arm;
mod export_star;
mod exports_key;
mod family_reach;
pub(crate) mod family_summary;
mod fetch_headers;
mod fetchbody;
mod fetchstop;
mod field_array_push;
mod field_test_narrowing;
mod field_truthy_filter;
mod fill_births;
mod find_absent;
mod finreg1;
mod first_store_order;
mod fn_birth;
mod fn_inst_default_proto;
mod fn_intrinsic_proto;
mod fn_ohop;
mod fn_proto_members;
mod fnproto_absent;
mod fnproto_noenum;
mod folded_call_own;
mod for_assign_counter;
mod for_await_values;
mod for_guard_narrow;
mod for_in_enumerable_keys;
mod for_in_json_revive;
mod for_in_key_read_enumerable;
mod for_in_key_store;
mod for_in_keys;
mod for_in_outer_local;
mod for_in_runs_per_key;
mod for_of_array_arm;
mod for_of_next_argument;
mod for_of_yield;
mod forin_array_keys;
mod forin_inst;
mod forin_key_string;
mod forin_recursion_fold;
mod freeze_objproto;
mod fresh_static_blocks;
mod from_args;
mod function_call_value;
mod function_ctor_without_interp;
mod function_values;
mod gen_members;
mod gen_not_callable;
mod gen_object_callee;
mod getter_contract;
mod global_gc;
mod global_namespace_store;
mod global_sentinel;
mod globesc1;
mod gopd_key;
mod guards1;
mod guards3;
mod hard_keeps_chain;
mod held_lengths;
mod hold_once;
mod host_accessor_descriptors;
mod host_member_store;
mod host_objects;
mod host_surface;
mod hub_install;
mod hub_tokens;
mod hub_wrap;
mod identity_routes;
mod idx_prim_call;
mod idx_self;
mod import_parent;
mod in_bounds;
mod in_bounds_read;
mod index_key_read;
mod indexed_callees;
mod indexed_owner;
mod indirect_eval_call;
mod inherits1;
mod inlined_class_factory;
mod inspdepth;
mod inspect1;
mod instance_nodes;
mod instanceof_buffer_false;
mod instanceof_class_has_instance;
mod int32_reads;
mod int_demand;
mod int_ranges;
mod int_webs;
mod internal_slot_no_property;
mod interp_from_facts;
mod iter_close;
mod iter_realm_value;
mod iterator_global;
mod iterator_helper_self_step;
mod iterator_join_includes;
mod iterator_result_validate;
mod iterproto_absent;
mod json_birth;
mod json_callbacks;
mod json_name_text;
mod json_object_proto_members;
mod json_own_keys;
mod json_positions;
mod json_positions_default;
mod json_protocol;
mod json_replacer_operand;
mod json_reviver_proxy;
mod json_rt;
mod json_tojson;
mod json_wild_parent;
mod key_replay;
mod key_signs;
mod key_strings;
mod late_slots;
mod layout_key;
mod ledger;
mod list_caps;
mod lit_accessor;
mod lit_pos;
mod load_relay;
mod locked_builtins;
mod locked_delete;
mod locked_store;
mod locked_top_define;
mod locked_top_store;
mod logical_and;
mod loop_condition_write;
mod loop_step;
mod made_root_calls;
mod map_entry_pairs;
mod map_identity_ops;
mod map_values;
mod mapkeys;
mod mathb1;
mod member_heritage;
mod memo_apply;
mod memo_context;
mod message_port_model;
mod method_identity;
mod method_sites;
mod model_call_args;
mod name_folds;
mod named_accessors;
mod named_lengths;
mod named_method_on_class_value;
mod named_native_delete;
mod names_define;
mod namespace_own_members;
mod namespace_own_static;
mod narrow_else;
mod native_accessor_get;
mod native_array_proto;
mod native_beside_top;
mod native_coercion;
mod native_construct;
mod native_fs;
mod native_given_proto;
mod native_given_runtime;
mod native_member;
mod native_parent_static;
mod native_proto;
mod native_regexp_proto;
mod native_target_accessor;
mod native_user_code;
mod nested_site_fold;
mod new_namespace_object;
mod new_target_value;
mod nexttick1;
mod node_dns_resolver_prototype;
mod node_rule_set;
mod node_v8_serde_prototype;
mod not_error;
mod not_instance;
mod null_proto_box_key;
mod null_this;
mod num_key;
mod numeric_key_names;
mod numkey;
mod object_keys_enumerable_read;
mod object_proto_constructor;
mod object_proto_test;
mod objproto_protocol;
mod obs_birth;
mod obs_in_test;
mod obs_superset_test;
mod one_arm_assign;
mod one_mask;
mod opaque_models;
mod option_name_merge;
mod order_independence;
mod outlined_body_narrowing;
mod own_data_stops_chain;
mod own_guarded_read;
mod own_helper_guard;
mod own_key_shadow;
mod own_keys_loop;
mod own_length;
mod own_prop_trap;
mod own_store_read;
mod own_values_proto;
mod ownabs1;
mod parent_value;
mod path_copy;
mod pfx_head;
mod plain_run_ctx;
mod plus_string;
mod predicate_operands;
mod prim_absent_member;
mod prim_result;
mod primb1;
mod primbrand;
mod private_accessor_reach;
mod private_field;
mod private_method_flow;
mod private_method_read;
mod private_set_no_chain;
mod private_static_evaluated;
mod procchdir;
mod process_argv;
mod process_listeners;
mod procon1;
mod procon10;
mod procon2;
mod procon3;
mod procon4;
mod procon4_emit;
mod procon7;
mod procon8;
mod procon9;
mod procpath;
mod promise_adopts_thenable;
mod promise_all_positions;
mod promise_all_result_instance;
mod proof_receivers;
mod proto_defined_key;
mod proto_key_read;
mod proto_lock_keys;
mod proto_value;
mod protocol_calls;
mod protocol_keys;
mod protocol_touch_births;
mod proxy_array_traps;
mod proxy_get_key_instance;
mod proxy_has_before_get;
mod proxy_late_site;
mod proxy_new_value;
mod proxy_receiver;
mod psym_absent;
mod pts_radix_sort;
mod pure_reads;
mod px1;
mod px_key_num;
mod px_native_this;
mod pxtrap;
mod quiet_sites;
mod quiet_strings;
mod r6defprop;
mod range_tightening;
mod raw1;
mod reach_accessor;
mod reach_proto_members;
mod reach_thenable;
mod realm_accessor_call;
mod realm_accessor_receivers;
mod realm_chain_computed_key;
mod realm_chain_members;
mod realm_present;
mod realm_proto_receiver;
mod realmval_stream_getters;
mod rebound_parent;
mod receiver_slots;
mod receiver_this;
mod record_iteration;
mod records;
mod recursive_births;
mod recv_call_cycle;
mod reflect_construct;
mod reflect_new_target;
mod reflect_value_call;
mod regex_capture_suffix;
mod regex_track_build;
mod regexp_chain_methods;
mod regexp_exec;
mod registry_prefix_runs;
mod replaceable_member;
mod replacer_tail;
mod req_names;
mod require_literal_runs;
mod respget1;
mod respjson1;
mod response_body;
mod rest_element;
mod rest_elements;
mod rest_elems;
mod rest_fields;
mod rest_instances;
mod rest_len;
mod rest_per_call_site;
mod rest_positions;
mod rest_shift;
mod rest_spread;
mod root4162;
mod runtime_errors;
mod runtime_helpers;
mod rx_match_all;
mod set_proto_result;
mod setproto_noseed;
mod shaped_key_accessors;
mod shared_native_call;
mod shared_run_site;
mod shared_site_fn;
mod sitew_literal_iife;
mod slice_call_array_like;
mod slice_positions;
mod sloppy_this_wrapper;
mod solve_singletons;
mod specialized_prototype;
mod spread_arguments;
mod spread_builder_own;
mod spread_builtin_own;
mod spread_callbacks;
mod spread_compose_elems;
mod spread_elements;
mod spread_enumerable;
mod spread_fn_elems;
mod spread_global;
mod spread_iterable_args;
mod spread_root;
mod st2;
mod static_call_value;
mod static_name;
mod stdout_chain;
mod stdout_emit_decl;
mod step_done;
mod step_reason;
mod stop_dump_names;
mod stop_native_report;
mod stop_own;
mod store_relay;
mod storestab1;
mod str_regexp_create;
mod string_call_key;
mod string_own_keys;
mod string_prefix_keys;
mod sum_guard;
mod summary;
mod super_async_home;
mod super_heritage;
mod super_home_proto;
mod super_homes;
mod super_key;
mod super_native_callee;
mod super_spread;
mod switch_const_runs;
mod switch_mask_union;
mod switch_param_runs;
mod sym_key_chain;
mod sync_require;
mod ta_birth_prim;
mod ta_elements;
mod ta_key_miss;
mod ta_kind_read;
mod ta_owner_attached;
mod ta_protos;
mod ta_views;
mod tdz_seed;
mod text_site_runs;
mod top_element_key;
mod top_proto_store_each;
mod track_key;
mod trunc_locals;
mod type_export;
mod typed_array_detach;
mod typed_array_element_store;
mod typed_array_exact;
mod typed_array_from;
mod typed_array_in_bounds;
mod typed_array_key_bigint;
mod typed_array_key_read;
mod typed_array_length;
mod typed_array_names;
mod typed_array_numeric_key;
mod typed_array_symbol_absent;
mod typed_array_this_throws;
mod typed_elem;
mod undeclared_native_members;
mod unheld_key;
mod unknown_accessor_key;
mod unknown_seeds;
mod url_fresh;
mod usound2;
mod uuid_infix_keys;
mod value_run_context;
mod var_read_first;
mod wasm_construct_writes_no_intrinsic;
mod weakref1;
mod weakref_deref;
mod weakref_new;
mod weakref_ownless;
mod webs;
mod webs_solver;
mod work_charge;
mod worker_thread_values;
mod worker_value;
mod wrapper_proto_of;
mod wrapper_realm_chain;
mod written_global_ctor;
mod written_prim_method_receiver;
mod zero_sign;

use crate::{FactsConfig, ProgramFacts, SiteFacts, Verdict, compute};

/// The program `src` loaded beside an unseen module: `import "unseen-host"`
/// names a file the program does not contain, so its code runs at load and
/// may write any global (whole-program rule G). A control whose unknown value
/// comes from an undeclared global takes it from there.
pub(super) fn unseen(src: &str) -> String {
    format!("import \"unseen-host\";\n{src}")
}

/// The path a fixture is parsed and lowered under. The module kind (module
/// goal, strictness) of a `.ts` file comes from the nearest `package.json`
/// above it (`perry_parser::file_is_es_module_by_format`), and a bare
/// relative name resolves against the process cwd: a test run from a
/// checkout whose root `package.json` says `"type": "module"` would lower
/// every sloppy-script fixture as a module. A directory that holds no
/// `package.json` pins the kind to CommonJS whatever the cwd. The module's
/// key in `ProgramFacts` stays the bare `name`.
pub(crate) fn fixture_source_path(name: &str) -> String {
    format!("/nonexistent-perry-wpfacts-fixtures/{name}")
}

fn facts(src: &str) -> ProgramFacts {
    facts_with(src, FactsConfig::default())
}

/// `facts` with `--allow-computed-proto-writes` (DECISIONS 217): a computed or
/// copied key may run the `__proto__` setter, as in Node.
fn facts_allow_proto(src: &str) -> ProgramFacts {
    facts_with(
        src,
        FactsConfig {
            computed_proto_writes: true,
            ..FactsConfig::default()
        },
    )
}

fn facts_with(src: &str, mut cfg: FactsConfig) -> ProgramFacts {
    // Every test solve is bounded: a broken rule ends OVER (no facts, the
    // test fails) instead of running away.
    cfg.max_work.get_or_insert(50_000_000);
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = foreign_code(perry_hir::lower_module(&module, "t", "t.ts").expect("lowers"));
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// A module a fixture imports but does not include stands for code outside
/// the compiled program that runs at load: its resolved body is unseen.
/// (A specifier no file and no native module backs is an unresolved import,
/// which runs nothing and binds `true`: UNRES-IMPORT.) Builtin and realm
/// modules keep their kind.
pub(crate) fn foreign_code(mut hir: perry_hir::Module) -> perry_hir::Module {
    mark_foreign(&mut hir, true);
    hir
}

/// `foreign_code` for a harness that resolves `./` specifiers to its own
/// modules after lowering: only bare specifiers are foreign.
pub(crate) fn foreign_bare(mut hir: perry_hir::Module) -> perry_hir::Module {
    mark_foreign(&mut hir, false);
    hir
}

fn mark_foreign(hir: &mut perry_hir::Module, relative: bool) {
    for imp in &mut hir.imports {
        let s = imp.source.as_str();
        let bare = s.strip_prefix("node:").unwrap_or(s);
        if imp.resolved_path.is_some()
            || imp.is_native
            || crate::builtins::is_builtin_module(s)
            || bare == "process"
            || crate::builtins::node_module_ns(bare).is_some()
            || (!relative && (s.starts_with("./") || s.starts_with("../")))
        {
            continue;
        }
        imp.resolved_path = Some(fixture_source_path(s));
    }
}

/// The receivers of a read that are program values: `recv` tokens without
/// the TypeError arm (`undefined (TypeError)`, `null (TypeError)`, with or
/// without the `primitive:` prefix). A member read on `undefined` or `null`
/// throws (ECMA-262 13.3.2.1 / 7.1.18 RequireObjectCoercible), so the model
/// adds that arm wherever the receiver may be nullish (a read under a key the
/// model cannot show present may read `undefined`: 10.1.8.1 OrdinaryGet).
/// Tests that pin the program values a read sees drop it here; the arm
/// itself is pinned by `member_read_keeps_the_typeerror_arm`.
fn objects_of(v: &[String]) -> Vec<String> {
    v.iter()
        .filter(|r| !r.ends_with("(TypeError)"))
        .cloned()
        .collect()
}

/// The TypeError arm stays in the result set where the receiver may be
/// `undefined` or `null`: the read throws there (ECMA-262 13.3.2.1).
#[test]
fn member_read_keeps_the_typeerror_arm() {
    let pf = facts(
        r#"
        class A { p = 1; }
        function get(o: any) { return o.p; }
        console.log(get(new A()), get(undefined), get(null));
        "#,
    );
    let all: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == "p" && !s.is_call)
        .flat_map(|s| s.receivers.clone())
        .collect();
    assert!(
        all.iter().any(|r| r.ends_with("undefined (TypeError)")),
        "{all:?}"
    );
    assert!(
        all.iter().any(|r| r.ends_with("null (TypeError)")),
        "{all:?}"
    );
    assert_eq!(objects_of(&all), vec!["t.ts:A".to_string()], "{all:?}");
}

/// The template of the class written as `name`. The class of a block or function
/// can be registered under `name$<number>`.
fn tmpl<'a>(pf: &'a ProgramFacts, name: &str) -> &'a crate::TemplateFacts {
    let written = format!(":{name}");
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    pf.templates
        .iter()
        .find(|t| match t.display.rsplit_once('$') {
            Some((class, number)) if is_number(number) => class.ends_with(&written),
            _ => t.display.ends_with(&written),
        })
        .unwrap_or_else(|| panic!("template {name} in\n{}", pf.dump_text()))
}

fn field<'a>(t: &'a crate::TemplateFacts, k: &str) -> &'a crate::FieldFacts {
    t.fields.iter().find(|f| f.key == k).expect("field")
}

#[test]
fn constructor_only_field_is_readonly_definite_and_t0() {
    let pf = facts(
        r#"
        class P { x: number; constructor(x: number) { this.x = x; } }
        function get(p: P) { return p.x; }
        console.log(get(new P(1)));
        "#,
    );
    let p = tmpl(&pf, "P");
    assert!(p.prefix_stable, "{}", pf.dump_text());
    assert!(p.fixed_layout, "{}", pf.dump_text());
    let x = field(p, "x");
    assert!(x.readonly && x.definite);
    assert_eq!(x.kind.desc(), "num");
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

#[test]
fn post_construction_store_kills_readonly() {
    let pf = facts(
        r#"
        class P { x: number; constructor() { this.x = 1; } bump() { this.x = 2; } }
        const p = new P(); p.bump(); console.log(p.x);
        "#,
    );
    let p = tmpl(&pf, "P");
    assert!(!field(p, "x").readonly, "{}", pf.dump_text());
    assert!(p.prefix_stable);
}

#[test]
fn delete_is_hard() {
    let pf = facts(
        r#"
        class P { x = 1; y = 2; }
        const p = new P(); delete (p as any).x; console.log(p.y);
        "#,
    );
    assert!(!tmpl(&pf, "P").prefix_stable, "{}", pf.dump_text());
}

#[test]
fn define_property_is_hard() {
    let pf = facts(
        r#"
        class P { x = 1; }
        const p = new P(); Object.defineProperty(p, "x", { get() { return 5; } });
        console.log(p.x);
        "#,
    );
    assert!(!tmpl(&pf, "P").prefix_stable, "{}", pf.dump_text());
}

#[test]
fn any_alias_store_widens_kind() {
    let pf = facts(
        r#"
        class P { x: number = 1; }
        const p = new P(); const a: any = p; a.x = "s"; console.log(p.x);
        "#,
    );
    let x = field(tmpl(&pf, "P"), "x");
    assert!(!x.readonly);
    assert!(x.kind.desc().contains("str"), "{}", pf.dump_text());
}

#[test]
fn object_create_of_prototype_is_hard() {
    let pf = facts(
        r#"
        class P { x = 1; m() { return this.x; } }
        const o = Object.create(P.prototype); console.log(o.m(), new P().m());
        "#,
    );
    assert!(!tmpl(&pf, "P").prefix_stable, "{}", pf.dump_text());
}

#[test]
fn set_prototype_of_is_hard() {
    let pf = facts(
        r#"
        class P { x = 1; }
        class Q { y = 2; }
        const p = new P(); Object.setPrototypeOf(p, Q.prototype); console.log(p.x);
        "#,
    );
    assert!(!tmpl(&pf, "P").prefix_stable, "{}", pf.dump_text());
}

#[test]
fn closure_writer_is_post_construction() {
    let pf = facts(
        r#"
        class P { x = 1; }
        const p = new P();
        const set = () => { p.x = 3; };
        set(); console.log(p.x);
        "#,
    );
    assert!(!field(tmpl(&pf, "P"), "x").readonly, "{}", pf.dump_text());
}

#[test]
fn unknown_callee_escapes_argument() {
    let pf = facts(
        r#"import "unseen-host";

        class P { x = 1; }
        declare const ext: any;
        const p = new P(); ext(p); console.log(p.x);
        "#,
    );
    let p = tmpl(&pf, "P");
    assert!(p.escape.is_some() && !p.prefix_stable, "{}", pf.dump_text());
}

#[test]
fn method_call_resolves_one_target() {
    let pf = facts(
        r#"
        class P { x = 1; m() { return this.x; } }
        function f(p: P) { return p.m(); }
        console.log(f(new P()));
        "#,
    );
    let site = pf
        .sites
        .iter()
        .find(|s| s.key == "m" && s.is_call)
        .expect("call site");
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

#[test]
fn literal_template_facts() {
    let pf = facts(
        r#"
        function mk(n: number) { return { a: n, b: "s" }; }
        function rd(o: { a: number; b: string }) { return o.a; }
        console.log(rd(mk(1)));
        "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "a").expect("site");
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

#[test]
fn sabotage_plants_the_fact() {
    let src = r#"
        class P { x: number = 1; bump() { this.x++; } }
        const p = new P(); p.bump(); console.log(p.x);
    "#;
    let pf = facts(src);
    assert!(!field(tmpl(&pf, "P"), "x").readonly);
    let pf2 = facts_with(
        src,
        FactsConfig {
            relations: false,
            sabotage: Some("readonly:P.x".into()),
            dynamic_code: None,
            budget_secs: None,
            profile: false,
            max_pts: None,
            ..Default::default()
        },
    );
    assert!(field(tmpl(&pf2, "P"), "x").readonly);
    assert!(pf2.dump_text().contains("# sabotage readonly:P.x"));
    assert_ne!(pf.digest_for("t.ts"), pf2.digest_for("t.ts"));
}

/// Decision 150: dynamic code naming the global scope is no kill. The class
/// keeps its facts; the program's proofs are guarded by the runtime's
/// interpreted-prototype-write word instead.
#[test]
fn dynamic_code_reach_guards_instead_of_killing() {
    let mut reach = perry_hir::dynamic_code::DynamicCodeReach::default();
    reach.record_global("new Function(...) @ t.ts:4".into());
    let pf = facts_with(
        "class P { x = 1; m() { return this.x; } } console.log(new P().m());",
        FactsConfig {
            dynamic_code_reach: reach,
            relations: true,
            ..Default::default()
        },
    );
    assert!(pf.dynamic_code_reach.rebinds_global_functions());
    assert!(pf.relations_text().unwrap().contains("dynamicreach 1"));
    assert!(pf.interp.as_deref().unwrap().contains("dynamic_code_reach"));
    assert!(tmpl(&pf, "P").prefix_stable, "{}", pf.dump_text());
    assert!(field(tmpl(&pf, "P"), "x").readonly);
}

fn interp_cfg() -> FactsConfig {
    FactsConfig {
        dynamic_code: Some("E14 test".into()),
        ..Default::default()
    }
}

/// Interpreted code is ONE summary node (⊤): what is passed to a function
/// it made, and what such a function returns, escapes; a class whose
/// instances never reach it keeps every fact. `this` and locals that can
/// hold both get the class plus ⊤ (a checked proof in codegen).
#[test]
fn interpreted_function_is_a_summary_node() {
    let pf = facts_with(
        r#"
        class Kept { x: number; constructor(x: number) { this.x = x; } }
        class Given { y: number; constructor(y: number) { this.y = y; } }
        const body = ["return o"].join("");
        const f = new Function("o", body);
        const back = f(new Given(2));
        function rd(k: Kept) { return k.x; }
        let either: any = new Kept(3);
        if (back) either = back;
        console.log(rd(new Kept(1)), back.y, either.x);
        "#,
        interp_cfg(),
    );
    assert!(pf.interp.is_some(), "{}", pf.dump_text());
    let kept = tmpl(&pf, "Kept");
    assert!(
        kept.prefix_stable && kept.fixed_layout,
        "{}",
        pf.dump_text()
    );
    assert!(field(kept, "x").readonly);
    assert_eq!(field(kept, "x").kind.desc(), "num");
    let given = tmpl(&pf, "Given");
    assert!(!given.prefix_stable, "{}", pf.dump_text());
    assert!(field(given, "y").kind.top);
    // `either` holds Kept and ⊤ (the interpreted function's result).
    let kept_id = kept.class_id.unwrap();
    let mb = &pf.bindings[0];
    assert!(
        mb.locals
            .iter()
            .any(|(_, b)| b.other && b.class_ids == vec![kept_id]),
        "{:?}",
        mb.locals
    );
}

/// A ⊤ callee that may be the Function constructor (tsc's 84k calls) only
/// connects values that are already ⊤: an object that never reaches a ⊤
/// call keeps its facts.
#[test]
fn top_call_connects_only_top_values() {
    let pf = facts_with(
        r#"import "unseen-host";

        class Kept { x: number; constructor(x: number) { this.x = x; } }
        const u: any = (globalThis as any).someUnknown;
        const r = u("a", 1);
        function rd(k: Kept) { return k.x; }
        console.log(rd(new Kept(1)), r);
        "#,
        interp_cfg(),
    );
    assert!(pf.stats.top_calls > 0);
    assert!(pf.interp.is_some());
    let kept = tmpl(&pf, "Kept");
    assert!(kept.prefix_stable, "{}", pf.dump_text());
    assert!(field(kept, "x").readonly);
}

/// The bounds hold from the first constraint. Generation solves online
/// (`cons`/`edge` apply each rule to what the node already holds), so a
/// bound passed while the constraints are generated must stop the pass
/// there. The Next.js server spent 12+ minutes and 50 GB in generation,
/// with no bound in force yet.
#[test]
fn bounds_hold_during_generation() {
    let mut src = String::new();
    for i in 0..200 {
        src.push_str(&format!(
            "class C{i} {{ v = {i}; m() {{ return this.v; }} }}\n\
             function f{i}(x: any) {{ return x.m() + x.m() + x.m() + new C{i}().m() + [x, x].length; }}\n"
        ));
    }
    // Every body runs (DECISIONS 225: an uncalled body is not walked).
    for i in 0..200 {
        src.push_str(&format!("console.log(f{i}(new C{}()));\n", (i + 1) % 200));
    }
    let full = facts(&src);
    assert!(!full.stats.aborted);
    // An explicit node limit (max_pts / 8) far below what generation
    // creates: the analysis stops at it, claims nothing and names the limit
    // (the compile fails; there is no fallback).
    let bounded = facts_with(
        &src,
        FactsConfig {
            max_pts: Some(800),
            ..Default::default()
        },
    );
    assert!(bounded.stats.aborted && !bounded.stats.widened);
    let e = bounded.bound_error.as_deref().unwrap_or_default();
    assert!(
        e.contains("max_nodes") && e.contains("PERRY_FACTS_MAX_PTS"),
        "{e}"
    );
}

/// Re-binding a bound function (`f = f.bind(x)` in a loop) and calling or
/// constructing the result must reach a fixpoint: one bound value per bind
/// site for bound targets, and one merged call per bound value for the
/// calls the solver itself makes through a bound target.
#[test]
fn bind_chains_terminate() {
    let src = r#"
        let f: any = function (this: any, a: any) { return a; };
        let g: any = function (this: any, a: any) { this.a = a; };
        for (let i = 0; i < 3; i++) { f = f.bind(null, i); g = g.bind(null); }
        console.log(f(1), new g(2));
    "#;
    let pf = facts_with(
        src,
        FactsConfig {
            max_work: Some(2_000_000),
            ..Default::default()
        },
    );
    assert!(!pf.stats.aborted, "{}", pf.dump_text());
}

fn site<'a>(pf: &'a ProgramFacts, key: &str) -> &'a crate::SiteFacts {
    pf.sites
        .iter()
        .find(|s| s.key == key)
        .unwrap_or_else(|| panic!("site .{key} in\n{}", pf.dump_text()))
}

/// The iteration protocol written out by hand over builtin iterators
/// (array, `values()`, Map entries, Set): `next().value` is the element,
/// not a value from unmodeled code, and the source keeps its facts.
#[test]
fn builtin_iterator_next_yields_elements() {
    let pf = facts(
        r#"
        class A { a: number; constructor(a: number) { this.a = a; } }
        class B { b: number; constructor(b: number) { this.b = b; } }
        class C { c: number; constructor(c: number) { this.c = c; } }
        class D { d: number; constructor(d: number) { this.d = d; } }
        const xs = [new A(1), new A(2)];
        const it = xs[Symbol.iterator]();
        let s = 0;
        for (let r = it.next(); !r.done; r = it.next()) s += r.value.a;
        const ys = [new B(1)];
        const vi = ys.values();
        const v = vi.next();
        if (!v.done) s += v.value.b;
        const mp = new Map([["k", new C(3)]]);
        const ei = mp.entries();
        const e = ei.next();
        if (!e.done) s += e.value[1].c;
        const st = new Set([new D(4)]);
        const si = st.values();
        const w = si.next();
        if (!w.done) s += w.value.d;
        console.log(s);
        "#,
    );
    for k in ["a", "b", "c", "d"] {
        let st = site(&pf, k);
        assert!(!st.top, ".{k} receiver carries TOP\n{}", pf.dump_text());
        assert!(
            matches!(st.verdict, Verdict::T0Mono | Verdict::T0Set),
            ".{k}: {:?}\n{}",
            st.verdict,
            pf.dump_text()
        );
    }
}

/// for-of, spread and destructuring over a hand-written iterable flow the
/// user's `next().value` into the loop variable.
#[test]
fn user_iterable_flows_through_for_of_spread_destructuring() {
    let pf = facts(
        r#"
        class P { p: number; constructor(p: number) { this.p = p; } }
        class Bag {
          items: P[];
          constructor() { this.items = [new P(1), new P(2)]; }
          [Symbol.iterator]() {
            let i = 0;
            const items = this.items;
            return { next: () => i < items.length ? { value: items[i++], done: false } : { value: undefined, done: true } };
          }
        }
        const bag = new Bag();
        let s = 0;
        for (const x of bag) s += x.p;
        const [first] = bag;
        if (first) s += first.p;
        console.log(s + [...bag].length);
        "#,
    );
    for st in pf.sites.iter().filter(|s| s.key == "p") {
        assert!(!st.top, ".p receiver carries TOP\n{}", pf.dump_text());
    }
}

/// `this.k = v` in a constructor function is a birth writer of `new f()`
/// instances even when `this` already holds instances as the store is
/// generated (a nested `new f()` earlier in the program): the site is
/// marked construction-phase before its constraint applies.
#[test]
fn fn_instance_ctor_stores_are_birth_writers() {
    let pf = facts(
        r#"
        function Vec(this: any, x: number, y: number) {
          this.x = x;
          this.y = y;
        }
        Vec.prototype.add = function (this: any, o: any) {
          return new (Vec as any)(this.x + o.x, this.y + o.y);
        };
        const a = new (Vec as any)(1, 2);
        const b = a.add(new (Vec as any)(3, 4));
        console.log(b.x, b.y);
        "#,
    );
    let v = pf
        .templates
        .iter()
        .find(|t| t.display.ends_with(":Vec"))
        .unwrap_or_else(|| panic!("Vec in\n{}", pf.dump_text()));
    assert!(v.prefix_stable, "{}", pf.dump_text());
    assert!(field(v, "x").readonly, "{}", pf.dump_text());
    assert!(field(v, "y").readonly, "{}", pf.dump_text());
}

// Match the generator's reserved globals, so synthetic source node ids
// cannot accidentally double as the canonical unmodeled-value node.
fn copy_solver_model() -> crate::model::Model {
    use crate::model::{Model, TOP, TokKind, prim};
    let mut m = Model::default();
    assert_eq!(m.tok(TokKind::Top), TOP);
    m.top_tok_node = m.node_l("unmodeled");
    m.add_tok(m.top_tok_node, TOP);
    m.add_prim(m.top_tok_node, prim::ALL);
    m.thrown = m.node_l("thrown");
    m
}

#[test]
fn dense_prototype_copies_preserve_all_values_within_work_bound() {
    use crate::model::{Key, TOP, TokKind};
    // Abstract alternatives can form a cycle even though each concrete
    // prototype chain is acyclic. Exercise both sorted and hashed sets.
    for count in [40, 60] {
        let mut m = copy_solver_model();
        assert_eq!(m.tok(TokKind::Top), TOP);
        m.max_work = 500_000;
        let root = m.tok(TokKind::ObjectProto);
        let holders: Vec<_> = (0..24).map(|i| m.tok(TokKind::ModNs(i))).collect();
        let values: Vec<_> = (100..100 + count)
            .map(|i| m.tok(TokKind::ModNs(i)))
            .collect();
        let any = m.field_any(root);
        m.add(any, &values, 0);
        for &t in &holders {
            let pn = m.proto_node(t);
            m.add(pn, &holders, 0);
            m.add_tok(pn, root);
        }
        let mut reads = Vec::new();
        for i in 0..64 {
            let key = Key::Named(m.atom(&format!("property{i}")));
            for &t in &holders {
                reads.push(m.cv(t, key));
            }
        }
        m.solve();
        assert!(
            !m.aborted,
            "{count}-value copies aborted at {} work",
            m.work.get()
        );
        for n in reads {
            for &v in &values {
                assert!(m.nodes[n as usize].pts.contains_tok(v));
            }
        }
    }
}

#[test]
fn copy_updates_keep_independent_members_across_storage_growth() {
    use crate::model::{TOP, TokKind};
    let mut m = copy_solver_model();
    assert_eq!(m.tok(TokKind::Top), TOP);
    let src = m.node_l("source");
    let dst = m.node_l("destination");
    for i in 0..40 {
        let t = m.tok(TokKind::ModNs(i));
        m.add_tok(src, t);
    }
    m.edge(src, dst);
    m.solve();
    let extra = m.tok(TokKind::ModNs(1000));
    m.add_tok(dst, extra);
    for i in 40..65 {
        let t = m.tok(TokKind::ModNs(i));
        m.add_tok(src, t);
    }
    m.solve();
    assert!(m.nodes[dst as usize].pts.contains_tok(extra));
    assert!(!m.nodes[src as usize].pts.contains_tok(extra));
    assert_eq!(m.nodes[src as usize].pts.len(), 65);
    assert_eq!(m.nodes[dst as usize].pts.len(), 66);
}

#[test]
fn copying_a_base_into_a_superset_keeps_extra_values_and_primitives() {
    use crate::model::{TOP, TokKind, prim};
    let mut m = copy_solver_model();
    assert_eq!(m.tok(TokKind::Top), TOP);
    let src = m.node_l("source");
    let dst = m.node_l("destination");
    let values: Vec<_> = (0..40).map(|i| m.tok(TokKind::ModNs(i))).collect();
    m.add(src, &values, 0);
    let extra = m.tok(TokKind::ModNs(1000));
    m.add_tok(dst, extra);
    m.edge(src, dst);
    m.add_prim(src, prim::NUM);
    m.max_work = 100;
    m.solve();
    assert!(!m.aborted, "base copy used {} work", m.work.get());
    for t in values {
        assert!(m.nodes[dst as usize].pts.contains_tok(t));
    }
    assert!(m.nodes[dst as usize].pts.contains_tok(extra));
    assert!(!m.nodes[src as usize].pts.contains_tok(extra));
    assert_ne!(m.nodes[dst as usize].prim & prim::NUM, 0);
    m.max_work = 0;
    let later = m.tok(TokKind::ModNs(40));
    m.add_tok(src, later);
    m.add_prim(src, prim::STR);
    m.solve();
    assert!(m.nodes[dst as usize].pts.contains_tok(later));
    assert!(m.nodes[dst as usize].pts.contains_tok(extra));
    assert!(!m.nodes[src as usize].pts.contains_tok(extra));
    assert_ne!(m.nodes[dst as usize].prim & prim::STR, 0);
}

#[test]
fn set_snapshots_keep_sorted_members_across_copy_on_write_and_storage_growth() {
    let mut current = crate::pts::Pts::default();
    let mut snapshots = Vec::new();
    for i in 0..160 {
        snapshots.push(current.shared_clone());
        assert!(current.insert(300 - i));
    }
    for (i, snapshot) in snapshots.iter().enumerate() {
        let expected: Vec<_> = ((301 - i as u32)..=300).collect();
        assert_eq!(snapshot.len(), i);
        assert_eq!(snapshot.to_sorted(), expected);
    }
    assert_eq!(current.len(), 160);
    assert!(!current.insert(200));
}

#[test]
fn singleton_inclusion_keeps_concrete_destination_values_and_later_updates() {
    use crate::model::{TOP, TokKind, prim};
    let mut m = copy_solver_model();
    assert_eq!(m.tok(TokKind::Top), TOP);
    let src = m.node_l("singleton source");
    let dst = m.node_l("superset destination");
    let own = m.tok(TokKind::ModNs(1));
    m.add_tok(dst, own);
    m.add_tok(src, TOP);
    m.edge(src, dst);
    m.add_prim(src, prim::NUM);
    m.solve();
    assert!(m.nodes[dst as usize].pts.contains_tok(own));
    assert!(!m.nodes[src as usize].pts.contains_tok(own));
    let later = m.tok(TokKind::ModNs(2));
    m.add(src, &[later], prim::STR);
    m.solve();
    for t in [TOP, own, later] {
        assert!(m.nodes[dst as usize].pts.contains_tok(t));
    }
    assert_eq!(m.nodes[dst as usize].prim, prim::NUM | prim::STR);
    assert!(!m.aborted);
}

#[test]
fn observed_bases_avoid_recopying_pending_prefixes_and_keep_independent_members() {
    use crate::model::{TOP, TokKind, prim};
    for own_members in [false, true] {
        let mut m = copy_solver_model();
        assert_eq!(m.tok(TokKind::Top), TOP);
        let src = m.node_l("source with observed snapshot");
        let values: Vec<_> = (0..40).map(|i| m.tok(TokKind::ModNs(i))).collect();
        m.add(src, &values, prim::NUM);
        let mut destinations = Vec::new();
        let mut extras = Vec::new();
        for i in 0..1000 {
            let dst = m.node_l("snapshot destination");
            m.edge(src, dst);
            destinations.push(dst);
            if own_members {
                let own = m.tok(TokKind::ModNs(1000 + i));
                m.add_tok(dst, own);
                extras.push(own);
            }
        }
        let later = m.tok(TokKind::ModNs(40));
        m.add(src, &[later], prim::STR);
        // The bound measures the solve's deliveries, not setup.
        m.work.set(0);
        m.max_work = 6000;
        m.solve();
        assert!(
            !m.aborted,
            "observed-base copies used {} work (own={own_members})",
            m.work.get()
        );
        for (i, &dst) in destinations.iter().enumerate() {
            let n = &m.nodes[dst as usize];
            for &t in &values {
                assert!(n.pts.contains_tok(t));
            }
            assert!(n.pts.contains_tok(later));
            assert_eq!(n.prim, prim::NUM | prim::STR);
            if own_members {
                assert!(n.pts.contains_tok(extras[i]));
                assert!(!m.nodes[src as usize].pts.contains_tok(extras[i]));
            }
        }
    }
}

#[test]
fn observed_relay_bases_share_new_batches_without_enumerating_each_transfer() {
    use crate::model::{Cons, TOP, TokKind};
    let mut m = copy_solver_model();
    assert_eq!(m.tok(TokKind::Top), TOP);
    let src = m.node_l("source relay");
    let first: Vec<_> = (0..40).map(|i| m.tok(TokKind::ModNs(i))).collect();
    m.add(src, &first, 0);
    let mut destinations = Vec::new();
    for _ in 0..1000 {
        let dst = m.node_l("destination relay");
        m.edge(src, dst);
        destinations.push(dst);
    }
    m.cons(destinations[0], Cons::ThisTo { origin: TOP });
    let next: Vec<_> = (40..80).map(|i| m.tok(TokKind::ModNs(i))).collect();
    m.add(src, &next, 0);
    // The bound measures the solve's deliveries, not setup.
    m.work.set(0);
    m.max_work = 5000;
    m.solve();
    assert!(!m.aborted, "batch sharing used {} work", m.work.get());
    for dst in destinations {
        for &t in first.iter().chain(&next) {
            assert!(m.nodes[dst as usize].pts.contains_tok(t));
        }
    }
}

#[test]
fn ordered_batches_keep_prefixes_and_detach_later_appends() {
    use crate::delta::{Batch, Delta};
    let a = Batch::new(vec![4, 1, 7]);
    let b = Batch::new(vec![8, 2]);
    let mut delta = Delta::default();
    delta.push(9);
    delta.append_batch(&a);
    let mut saved = delta.clone();
    delta.append_batch(&b);
    delta.push(0);
    assert_eq!(
        delta.iter().copied().collect::<Vec<_>>(),
        vec![9, 4, 1, 7, 8, 2, 0]
    );
    assert_eq!(saved.iter().copied().collect::<Vec<_>>(), vec![9, 4, 1, 7]);
    delta.clear();
    saved.push(3);
    assert_eq!(
        saved.iter().copied().collect::<Vec<_>>(),
        vec![9, 4, 1, 7, 3]
    );
    assert_eq!(
        a.tokens().iter().copied().collect::<Vec<_>>(),
        vec![4, 1, 7]
    );
    assert!(delta.is_empty());
}

#[test]
fn small_observed_sets_preserve_superset_members_without_recopying_values() {
    use crate::model::{TOP, TokKind};
    // The same shape at three sizes: the work is a fixed amount per
    // destination, so it grows with the size and no faster.
    for size in [1000u32, 2000, 4000] {
        let mut m = copy_solver_model();
        let src = m.node_l("small shared source");
        let a = m.tok(TokKind::ModNs(1));
        let b = m.tok(TokKind::ModNs(2));
        m.add(src, &[a, b], 0);
        let mut destinations = Vec::new();
        let mut extras = Vec::new();
        for i in 0..size {
            let dst = m.node_l("small superset");
            let extra = m.tok(TokKind::ModNs(1000 + i));
            m.add_tok(dst, extra);
            m.edge(src, dst);
            destinations.push(dst);
            extras.push(extra);
        }
        // The bound measures the solve's deliveries, not setup. The source
        // pops once and delivers along each edge: one coverage check, and
        // one probe of the subset memo (rule SUBSET-MEMO: a probe is work;
        // without the memo the edge costs the check alone). No member is
        // copied a second time.
        let per_edge = 2;
        m.work.set(0);
        m.max_work = per_edge * size as u64;
        m.solve();
        assert!(!m.aborted, "small supersets used {} work", m.work.get());
        assert_eq!(m.work.get(), per_edge * size as u64);
        for (i, dst) in destinations.into_iter().enumerate() {
            for t in [a, b, extras[i]] {
                assert!(m.nodes[dst as usize].pts.contains_tok(t));
            }
        }
        assert!(!m.nodes[src as usize].pts.contains_tok(TOP));
        assert!(
            extras
                .into_iter()
                .all(|t| !m.nodes[src as usize].pts.contains_tok(t))
        );
    }
}

#[test]
fn equal_snapshot_groups_keep_old_owners_covered_after_coalescing() {
    use crate::model::TokKind;
    let mut m = copy_solver_model();
    let src = m.node_l("first group");
    let values: Vec<_> = (0..40).map(|i| m.tok(TokKind::ModNs(i))).collect();
    m.add(src, &values, 0);
    let mut first = Vec::new();
    for _ in 0..500 {
        let dst = m.node_l("first owner");
        m.edge(src, dst);
        first.push(dst);
    }
    let other = m.node_l("larger equal group");
    m.add(other, &values, 0);
    let mut second = Vec::new();
    for _ in 0..2000 {
        let dst = m.node_l("second owner");
        m.edge(other, dst);
        second.push(dst);
    }
    m.edge(src, second[0]);
    let added = m.tok(TokKind::ModNs(40));
    m.add_tok(src, added);
    // The bound measures the solve's deliveries, not setup.
    m.work.set(0);
    m.max_work = 5000;
    m.solve();
    assert!(!m.aborted, "coalesced snapshots used {} work", m.work.get());
    for dst in first {
        assert!(m.nodes[dst as usize].pts.contains_tok(added));
    }
    for (i, dst) in second.into_iter().enumerate() {
        assert_eq!(m.nodes[dst as usize].pts.contains_tok(added), i == 0);
    }
    assert!(!m.nodes[other as usize].pts.contains_tok(added));
}

#[test]
fn delivered_cardinality_proves_batch_adoption_with_independent_storage() {
    use crate::model::TokKind;
    let mut m = copy_solver_model();
    let src = m.node_l("source relay");
    let first: Vec<_> = (0..40).map(|i| m.tok(TokKind::ModNs(i))).collect();
    m.add(src, &first, 0);
    let mut destinations = Vec::new();
    for _ in 0..1000 {
        let dst = m.node_l("destination relay");
        m.edge(src, dst);
        destinations.push(dst);
    }
    m.solve();
    assert!(!m.aborted);
    // Preserve every value while giving each old destination its own
    // allocation: the proof must not depend on accidental sharing.
    for &dst in &destinations {
        let mut pts = crate::pts::Pts::default();
        for &t in &first {
            pts.insert(t);
        }
        m.nodes[dst as usize].pts = pts;
    }
    let own = m.tok(TokKind::ModNs(1000));
    m.add_tok(destinations[999], own);
    let next: Vec<_> = (40..80).map(|i| m.tok(TokKind::ModNs(i))).collect();
    m.add(src, &next, 0);
    m.work.set(0);
    m.max_work = 2000;
    m.solve();
    assert!(!m.aborted, "cardinality batches used {} work", m.work.get());
    for (i, dst) in destinations.into_iter().enumerate() {
        let n = &m.nodes[dst as usize];
        for &t in first.iter().chain(&next) {
            assert!(n.pts.contains_tok(t));
        }
        assert_eq!(n.pts.contains_tok(own), i == 999);
    }
    assert!(!m.nodes[src as usize].pts.contains_tok(own));
}

#[test]
fn new_subscribers_receive_current_values_once_and_then_later_deliveries() {
    use crate::model::TokKind;
    for group in [5, 20] {
        let mut m = copy_solver_model();
        let src = m.node_l("publisher");
        let a = m.tok(TokKind::ModNs(1));
        let b = m.tok(TokKind::ModNs(2));
        let c = m.tok(TokKind::ModNs(3));
        let mut destinations = Vec::new();
        for token in [a, b, c] {
            m.add_tok(src, token);
            for _ in 0..group {
                let dst = m.node_l("subscriber");
                m.edge(src, dst);
                destinations.push(dst);
            }
        }
        // The bound measures the solve's deliveries, not setup.
        m.work.set(0);
        m.max_work = group as u64 * 9;
        m.solve();
        assert!(!m.aborted, "late subscribers used {} work", m.work.get());
        for &dst in &destinations {
            for t in [a, b, c] {
                assert!(m.nodes[dst as usize].pts.contains_tok(t));
            }
        }
        let d = m.tok(TokKind::ModNs(4));
        m.add_tok(src, d);
        m.work.set(0);
        m.max_work = group as u64 * 4;
        m.solve();
        assert!(!m.aborted);
        for dst in destinations {
            for t in [a, b, c, d] {
                assert!(m.nodes[dst as usize].pts.contains_tok(t));
            }
        }
    }
}

#[test]
fn cjs_literal_registry_paths_do_not_merge_unrelated_exports() {
    let pf = facts(
        r#"
        class Left { x = 1; }
        class Right { x = "right"; }
        __perry_register_path_module("/cjsr-left.js", new Left());
        __perry_register_path_module("/cjsr-right.js", new Right());
        const left = __perry_require_path_module("/cjsr-left.js");
        const right = __perry_require_path_module("/cjsr-right.js");
        console.log(left.x, right.x);
    "#,
    );
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "x").collect();
    assert_eq!(sites.len(), 2, "{}", pf.dump_text());
    assert!(
        sites.iter().all(|s| s.verdict == Verdict::T0Mono),
        "{}",
        pf.dump_text()
    );
    assert_ne!(sites[0].receivers, sites[1].receivers);
}

#[test]
fn cjs_nonliteral_publication_can_replace_literal_path() {
    let pf = facts(
        r#"
        class Left { x = 1; }
        class Right { x = "right"; }
        __perry_register_path_module("/cjsr-left.js", new Left());
        function publish(path) { __perry_register_path_module(path, new Right()); }
        publish("/cjsr-left.js");
        console.log(__perry_require_path_module("/cjsr-left.js").x);
    "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_ne!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

#[test]
fn cjs_dynamic_lookup_keeps_all_publications() {
    let pf = facts(
        r#"
        class Left { x = 1; }
        class Right { x = "right"; }
        __perry_register_path_module("/cjsr-left.js", new Left());
        __perry_register_path_module("/cjsr-right.js", new Right());
        function read(path) { return __perry_require_path_module(path).x; }
        console.log(read("/cjsr-left.js"), read("/cjsr-right.js"));
    "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    // Two object receivers, plus the nullish TypeError arm of a registry miss
    // (`requirePathModule` may return undefined): the arm is named, not counted.
    assert_eq!(
        site.receivers,
        ["t.ts:Left", "t.ts:Right", "primitive:undefined (TypeError)"],
        "{}",
        pf.dump_text()
    );
    assert_eq!(site.verdict, Verdict::T0Set, "{}", pf.dump_text());
}

#[test]
fn cjs_registry_summary_does_not_reach_every_module() {
    let mut source = String::new();
    for i in 0..20 {
        source.push_str(&format!("class C{i} {{ x = {i}; }} __perry_register_path_module(\"/cjsr-{i}.js\", new C{i}());\n"));
    }
    source.push_str("console.log(__perry_require_path_module(\"/cjsr-0.js\").x);");
    let pf = facts(&source);
    for i in 0..20 {
        assert!(
            tmpl(&pf, &format!("C{i}")).prefix_stable,
            "{}",
            pf.dump_text()
        );
    }
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

#[test]
fn cjs_cache_slot_holds_its_own_record() {
    // CJL2: a static edge of a program that is not closed reads its target's
    // cache slot by its literal path. The runtime caches a record under its
    // own canonical path only, so that slot holds the record published under
    // it (and whatever user code stores there), never every record the
    // registry summary holds.
    let pf = facts(
        r#"
        class A { x = 1; }
        class B { x = 2; }
        const cache = __perry_declared_keys("/cjsc-a.js", "/cjsc-b.js");
        const ra = { exports: new A(), __perry_cjs_record: true };
        const rb = { exports: new B(), __perry_cjs_record: true };
        cache["/cjsc-a.js"] = ra;
        cache["/cjsc-b.js"] = rb;
        __perry_register_path_module("/cjsc-a.js", ra);
        __perry_register_path_module("/cjsc-b.js", rb);
        __perry_cjs_install(cache, undefined);
        const cached = cache["/cjsc-a.js"];
        console.log(cached.exports.x);
    "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_eq!(site.receivers.len(), 1, "{}", pf.dump_text());
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

/// `require.cache` (`__perry_declared_keys`) has a null prototype: a read by
/// a computed key holds the records and `undefined`, never what
/// `Object.prototype` holds (its `constructor`: `Object`, `Function`). A
/// store on what such a read returns (the loader's `child.parent = module`)
/// is then a store on a record, not on a builtin (E20), and a call of it is
/// no `Function(...)` call (E14). With `Object.prototype` as the prototype
/// (`__perry_declared_keys_object`) the same read reaches the builtins, and a
/// store under a key the realm does not read back (`name`, `parent`) is
/// their own field (rule R1, `realm_reads_store`).
fn null_proto_read(births: &str, key: &str) -> Option<String> {
    let pf = facts(&format!(
        r#"
        class Parent {{ x = 1; }}
        class Child {{ y = 2; }}
        const cache = {births}("/npr-a.js", "/npr-b.js");
        cache["/npr-a.js"] = new Child();
        function read(path) {{ return cache[path]; }}
        const parent = new Parent();
        const got = read(String(Math.random()));
        if (got !== undefined) got.{key} = parent;
        console.log(parent.x);
    "#
    ));
    tmpl(&pf, "Parent").escape.clone()
}

#[test]
fn a_computed_read_of_a_null_prototype_record_stops_at_the_record() {
    assert_eq!(null_proto_read("__perry_declared_keys", "parent"), None);
    assert_eq!(null_proto_read("__perry_declared_keys", "name"), None);
    assert_eq!(null_proto_read("__perry_declared_keys", "__proto__"), None);
    assert_eq!(
        null_proto_read("__perry_declared_keys_object", "name"),
        None
    );
    // The runtime reads by name only (owner 2026-11-24 #1; DEC 250): a
    // `__proto__` store into an Object-prototype record escapes nothing.
    assert_eq!(
        null_proto_read("__perry_declared_keys_object", "__proto__"),
        None
    );
    assert_eq!(
        null_proto_read("__perry_declared_keys_object", "parent"),
        None
    );
}

#[test]
fn cjs_main_is_one_record_and_does_not_alias_every_export() {
    let pf = facts(
        r#"
        class Value { x = 1; }
        __perry_cjs_install(__perry_declared_keys(), { exports: undefined, __perry_cjs_record: true });
        const first = process.mainModule;
        const second = process.mainModule;
        first.exports = new Value();
        Object.defineProperties(first, { tag: { value: 1 } });
        console.log(second.exports.x);
    "#,
    );
    assert!(tmpl(&pf, "Value").prefix_stable, "{}", pf.dump_text());
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert_eq!(site.verdict, Verdict::T0Mono, "{}", pf.dump_text());
}

#[test]
fn cjs_main_record_reaches_code_through_process_main_module() {
    // The installed main record is what `process.mainModule` reads: a store
    // through it is a store on the record, not lost to unmodeled code.
    let pf = facts(
        r#"
        class Value { x = 1; }
        __perry_cjs_install(__perry_declared_keys(), new Value());
        process.mainModule.x = "written";
    "#,
    );
    let x = field(tmpl(&pf, "Value"), "x");
    assert!(!x.readonly, "{}", pf.dump_text());
    assert!(
        x.kind.prims & crate::model::prim::STR != 0,
        "{}",
        pf.dump_text()
    );
}

#[test]
fn define_properties_invokes_own_descriptor_getters() {
    let pf = facts(
        r#"
        class Value { x = 1; }
        const target = {};
        const descriptors = { get a() { return { value: new Value() }; } };
        Object.defineProperties(target, descriptors);
        console.log(target.a.x);
    "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert!(
        site.receivers.iter().any(|r| r.ends_with(":Value")),
        "{}",
        pf.dump_text()
    );
}

#[test]
fn cjs_main_can_carry_a_user_iterator_protocol() {
    let pf = facts(
        r#"
        class Value { x = 1; }
        __perry_cjs_install(__perry_declared_keys(), { exports: undefined, __perry_cjs_record: true });
        const main = process.mainModule;
        main[Symbol.iterator] = () => main;
        main.next = () => ({ value: new Value(), done: false });
        for (const value of main) { console.log(value.x); break; }
    "#,
    );
    let site = pf.sites.iter().find(|s| s.key == "x").expect("site");
    assert!(
        site.receivers.iter().any(|r| r.ends_with(":Value")),
        "{}",
        pf.dump_text()
    );
}

#[test]
fn own_descriptor_enumeration_observes_late_accessor_constraints() {
    // Solver constraints activate in points-to order, independently of the
    // source order: a previously enumerated holder must retain its getter
    // subscription when a later constraint supplies an own accessor.
    let pf = facts(
        r#"
        class Target {}
        class Value { x = 1; }
        const target = new Target();
        const descriptors = {};
        Object.defineProperties(target, descriptors);
        Object.defineProperty(descriptors, "a", { get() { return { value: new Value() }; } });
        console.log(target.a.x);
    "#,
    );
    // The getter ran: its `{ value: Value }` is a descriptor
    // `defineProperties` reads, so `target.a` holds the `Value`. (FVA 4.3a:
    // `descriptors` gains `a` as an accessor key, so the descriptor value is
    // the getter's result, not an unknown accessor's.)
    let x: Vec<_> = pf.sites.iter().filter(|s| s.key == "x").collect();
    assert!(!x.is_empty(), "{}", pf.dump_text());
    assert!(
        x.iter()
            .all(|s| s.receivers.iter().any(|r| r.ends_with(":Value"))),
        "{}",
        pf.dump_text()
    );
}

mod markers;
use markers::marker_model;

mod array_iter_lock;
mod async_result;
mod async_step_done;
mod builtin_ctor_statics;
mod collection_entries;
mod concat;
mod concat_elements;
mod console_output_arguments;
mod console_protocol;
mod constructor_values;
mod cycle_e20_own_field;
mod cycle_locked_member;
mod date_methods;
mod declared_constructor;
mod declared_global_write;
mod declared_view_buffer;
mod e11_null_parent;
mod ek;
mod ek_rest;
mod extres;
mod field_read_calls;
mod fn_prototype_constructor;
mod gen_next;
mod gen_proto_lock;
mod gen_proto_members;
mod generator_results;
mod generator_resume_arguments;
mod get_absent;
mod gk;
mod gk3b;
mod gl2;
mod gl3;
mod gl4;
mod global_handed_writes_no_global;
mod global_unresolved;
mod guard_once;
mod guard_presence;
mod helper_protocols;
mod host_helpers;
mod hraise_red;
mod hubon_red;
mod idx_member;
mod inspkey;
mod iter_result_array;
mod iterdone;
mod key_concat;
mod key_fn_shape;
mod key_shape;
mod keycall1;
mod keyset_store;
mod method_this_escape;
mod native_parent;
mod native_parent_program_class;
mod native_proto_member;
mod native_push;
mod native_value_call;
mod nparg_error_args;
mod ns_inherit;
mod ns_receiver;
mod offset_twins;
mod param_key_shape;
mod pk;
mod primitive_this;
mod promise_capability_executor;
mod proto_own_call;
mod protokey;
mod psettle;
mod realm_read_static;
mod regexp_results;
mod regexp_species_keyed;
mod signatures;
mod sink_result;
mod spec_step_gets;
mod static_native_parent;
mod stepout;
mod string_iter_lock;
mod string_methods;
mod string_results;
mod string_this;
mod tokid_parent;
mod top_store_handed_builtins;
mod typed_array_methods;
mod typed_locale_args;
mod uirow;
mod vbuf_red;
mod w3e;
mod w3g;
mod web_timer_methods;

/// Export the exact facts fixtures for an independent runtime/Node oracle.
/// Disabled in ordinary tests; the lane runner sets HLC_FIXTURE_DIR.
fn dump_helper_fixture(src: &str) {
    if let Ok(dir) = std::env::var("HLC_FIXTURE_DIR") {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        src.hash(&mut h);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            std::path::Path::new(&dir).join(format!("{:016x}.ts", h.finish())),
            src,
        )
        .unwrap();
    }
}

#[test]
fn borrowed_function_method_fact_fails_closed_on_alias_and_top_writes() {
    assert!(
        facts("console.log((function() { return 1; }).call(null));")
            .fnproto_borrow_written
            .is_none()
    );
    assert!(
        facts("const p = Function.prototype; p.call = function() {}; ")
            .fnproto_borrow_written
            .is_some()
    );
    assert!(
        facts("const p = Function.prototype; p.apply = function() {}; ")
            .fnproto_borrow_written
            .is_some()
    );
    assert!(
        facts("import \"unseen-host\"; const p = missing(); p.call = function() {}; ")
            .fnproto_borrow_written
            .is_some()
    );
    // A bind-specific write must not prevent a call/apply proof.
    assert!(
        facts("Function.prototype.bind = function() {}; ")
            .fnproto_borrow_written
            .is_none()
    );
}

mod builtin_fn_storage;
mod numeric_property_store;
mod shared_sets;

mod builtin_missing_member;

mod annexb_alias;
mod primitive_operand_to_primitive;
mod shaped_key_proto_methods;
mod uri_coercion;

mod accessor_lookup_values;
mod buffer_iterator_absent;
mod buffer_namespaces;
mod builtin_load_identity;
mod child_process_spawn_effects;
mod ee_store;
mod ee_store_init;
mod error_namespaces;
mod event_listener_keys;
mod fresh_proto_chain;
mod fs_path_operand;
mod host_browser_effects;
mod host_fs_effects;
mod host_fs_read_effects;
mod host_inspector_effects;
mod host_performance_intl;
mod host_stream_effects;
mod http_layout_birth;
mod http_server_object;
mod module_esm_sync;
mod native_fs_effects;
mod native_fs_watch;
mod native_module_ref;
mod native_process;
mod native_util_types_effects;
mod net_is_ip_effects;
mod number_bigint_ns;
mod proxy_full;
mod proxy_recv;
mod proxy_self_target;
mod px_arm;
mod realm_object_proto_member;
mod url_parse_effects;
mod web_stream_subclass;

mod acc_key_bfn;
mod accessor_from_census;
mod accessor_mix_per_kind;
mod accown1;
mod accregion;
mod accsite1;
pub(crate) mod amp_flow;
mod amp_k3;
mod amp_loop;
mod an11;
mod an13;
mod an4;
mod an6;
mod an8;
mod animoom5;
mod any_key_builtin_method;
mod arguments_iterator;
mod arm_maker;
mod arr_absent;
mod async_step_self_call;
mod atomics_wait_decl;
mod b1_conv;
mod birth1;
mod birth_field_own;
mod birthdef1;
mod bns_recv;
mod bool_value;
mod buffer_births;
mod buffer_callee;
mod builtin_ctor_number_key;
mod builtin_results;
mod callregion;
mod case_typeof;
mod cjs_cache_exact;
mod cjs_fresh_key;
mod cjs_module_statics;
mod cliffd;
mod computed_proto_writes;
mod computed_realm_proto;
mod const_src;
mod cover3;
mod create_require_members;
mod d1;
mod d3accessor;
mod date_then;
mod default_import_namespace;
mod deferred_class_parent;
mod delsym_walk;
mod diag_channel_model;
mod dyn_src;
mod elems1;
mod emitter_value;
mod env1;
mod et1;
mod ev1;
mod evteff;
mod f3native;
mod f4native;
mod f5fpcall;
mod fetch_body_readers;
mod fn_number_key;
mod forin1;
mod forin_narrow;
mod forin_own_get;
mod fresh_root;
mod fs_callbacks;
mod fs_sync_fd_decl;
mod generator_proto_of;
mod getter_forms;
mod getter_producer_slots;
mod getter_result_decls;
mod getv1;
mod given_proto_census;
mod given_proto_members;
mod global_all;
mod global_computed_round_trip;
mod global_define_accessor;
mod global_define_navigator;
mod global_define_value_call;
mod global_self_store;
mod globget;
mod groups_arg;
mod gs1;
mod gs2;
mod guardsound1;
mod hasown1;
mod held_realm_flow;
mod held_realm_verdicts;
mod host_report_listener;
mod hostchain;
mod hostval3;
mod html_text;
mod in1;
mod key2;
mod key_inherit;
mod key_object;
mod key_sym_ns;
mod key_sym_read;
mod keysym;
mod lazy3g_accessor_global;
mod lazy_dst;
mod ledg1;
mod ledg2;
mod ledg3;
mod lit_fact;
mod local_versions;
mod match_indices;
mod mixed_builtin_receiver;
mod mixed_key_read;
mod multi_run;
mod namespace_any_read;
mod namespace_patched_by_interp;
mod native_dispatch;
mod native_dispatch_builtin;
mod native_export;
#[cfg(feature = "native-frontend-host")]
mod native_language_apply;
mod native_stdin_handle;
mod navigator_decl;
mod navigator_store;
mod new_target_adder;
mod new_verdicts;
mod nocall1;
mod node_certificate;
mod node_promise_hooks;
mod not_unit;
mod notunit6;
mod notunit7;
mod notunit9;
mod ns_own_acc;
mod ns_prim_call;
mod nsprim;
mod object_prototype_method_calls;
mod object_sum_loop;
mod offered_memo;
mod once_removal;
mod onchange1;
mod onchg2;
mod oproto_red;
mod optimistic_json_key;
mod path_posix_decl;
mod peelk18;
mod peelk19;
mod peelk20;
mod peelk21;
mod peelk22;
mod peelk23;
mod performance_store;
mod plain_store_replay;
mod prim_call;
mod prim_eq;
mod prim_eq_sym;
mod prim_recv;
mod proto_may_store;
mod proto_recv;
mod proto_set_own;
mod r6next;
mod r9birth1;
mod r9birth2;
mod r9birth3;
mod r9birth4;
mod r9birth5;
mod r9birth6;
mod r9birth7;
mod r9birth8;
mod r9key1;
mod r9key2;
mod r9read1;
mod r9read10;
mod r9read11;
mod r9read2;
mod r9read3;
mod r9read4;
mod r9read5;
mod r9read6;
mod r9read7;
mod r9read8;
mod r9read9;
mod r9sites1;
mod r9sites3;
mod r9sites5;
mod r9sites6;
mod r9sites7;
mod r9store1;
mod r9store2;
mod r9store3;
mod r9store4;
mod r9store5;
mod r9store6;
mod raybox15;
mod raybox2;
mod rb8;
mod realm_ctor_value_new;
mod realmval;
mod received_text;
mod recv_chain;
mod refold1;
mod regexp_statics;
mod require_resolve_decl;
/// Rule R-REST-OWN: a rest binding store writes the fresh array only.
mod rest_own;
mod rootkey;
mod rulem1;
mod run_births;
mod runtime_held;
mod scope_a;
mod search_params_own_iterator;
mod siteb1;
mod siteb4;
mod siteb5;
mod siteb6;
mod siteb7;
mod skinfa1;
mod skinfa3;
mod skinfa8;
mod skinforin1;
mod skinroot10;
mod skinroot11;
mod skinroot14;
mod skinroot17;
mod skinroot19;
mod skinroot24;
mod skinroot31;
mod skinroot32;
mod skinroot35;
mod skinroot39;
mod skinroot6;
mod skinroot9;
mod sound1;
mod split_const;
mod spread_from_census;
mod spread_key;
mod spread_projections;
mod spread_proto_define;
mod static_field_self_new;
mod static_species_accessor;
mod str_finite;
mod subset_memo;
mod substr1;
mod super_ctor;
mod switch_total;
mod sym_define;
mod sym_id;
mod symbol_accessor_self_read;
mod symfor_call;
mod symglob1;
mod symkey1;
mod synth1;
mod thisbind1;
mod throw_extent;
mod topc;
mod typeof_call;
mod typeof_object;
mod typeof_str;
mod unres_import;
mod unstated;
mod url_setter_decls;
mod using_dispose;
mod util_call_sites;
mod value_kinds;
mod w10_idx;
mod w3h;
mod w3j;
mod w3k;
mod w3l;
mod wbound;
mod whyhold1;
mod widened_finite_keys;
mod worker_msg;
mod worker_report;
mod worker_then;
mod wrap_getter;
