# NUM seed audit

Every non-test use of `prim::NUM` in perry-wpfacts, one row each. A **seed** puts NUM into a node; its citation names the runtime function or the codegen lowering that produces the value, which must be a plain double (canonical IEEE, never a NaN-boxed tag). A **read/map** row tests the fact or maps a family to its prims and seeds nothing.

There are no non-test callers of `JSValue::int32` in perry-runtime or perry-stdlib. So every runtime Number below is built by `JSValue::number` / `as f64` / f64 arithmetic. Raw-bits ingress (v8.deserialize, bun:ffi f64/f32) is not modeled by wpfacts (those values are ⊤).

`tests/num_seeds_audit.rs` fails when the count of `prim::NUM` uses of a function (or of a module constant) differs from this table, so a new seed cannot land without a row. The rows name the function and no line, because any edit above a use moves its line. The rows of one function are in the order of its uses.

| file:function | kind | value and producer |
|---|---|---|
| `derive/template/facts.rs:fixed` | read/map | read: tests or masks the fact, seeds nothing |
| `gen_rest.rs:expr_rest` | seed | native-module `array.push` new length: perry-runtime array/push_pop.rs js_array_push_f64 (length re-read, `as f64`) |
| `gen_rest.rs:expr_rest` | seed | native-module receiver method count: perry-runtime returns `as f64`; NUM joined with the call's own result node |
| `gen_rest.rs:expr_rest` | seed | `os.userInfo({ encoding: "buffer" })` text field bytes: a Buffer element read, perry-runtime buffer (u8 `as f64`) |
| `gen_rest.rs:expr_rest` | seed | `os.userInfo({ encoding: "buffer" })` `uid` / `gid`: perry-runtime os.rs js_os_user_info_impl (`as f64`) |
| `gen_rest.rs:expr_rest` | seed | Expr::DateNow: perry-runtime date.rs js_date_now (f64 ms) |
| `gen_rest.rs:expr_rest` | seed | Expr::DateParse: perry-runtime date.rs js_date_parse (f64, NaN on failure = canonical f64 NaN) |
| `gen_rest.rs:expr_rest` | seed | Expr::DateUtc: perry-runtime date.rs js_date_utc (f64) |
| `gen_rest.rs:expr_rest` | seed | HIR Math intrinsics (prim_kids): codegen expr/math_simple.rs (llvm.*.f64) and perry-runtime math.rs js_math_* (f64 arithmetic) |
| `gen_rest.rs:expr_rest` | seed | `math_range` result (ToNumber of a Math operand): codegen expr/dispatch.rs lower_math_operand / js_number_coerce (f64) |
| `gen_rest.rs:expr_rest` | seed | ParseInt/ParseFloat/NumberCoerce: perry-runtime builtins/numbers.rs js_parse_int, js_parse_float, js_number_coerce (f64) |
| `gen_rest.rs:expr_rest` | seed | `+x` / ToNumber helper result: codegen unary lowering (fadd 0 / js_number_coerce, f64) |
| `builtins/intrinsic/prototype_calls.rs:native_prims` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/namespace_calls/statics/timers.rs:timer_call` | seed | timers: ret_tok(timer) + NUM, so NUM\|timer object, never NUM-only. The NUM bit is a spurious over-approximation (REVIEW-p3 D2.5) |
| `builtins/namespace_calls/statics/array_from.rs:array_from` | seed | Array.from map-callback index: perry-runtime array iteration passes the index `as f64` |
| `builtins/namespace_calls/statics/array_from.rs:from_construct` | seed | Array.from constructor length argument: NUM\|UNDEF; an array length `as f64` |
| `builtins/namespace_calls/statics/array_from.rs:array_from_async` | seed | Array.fromAsync map-callback index: perry-runtime promise/async_step.rs AFA_INDEX, an f64 counter |
| `builtins/namespace_calls/statics.rs:process_host_args` | seed | process `exit`/`beforeExit` listener argument: perry-runtime os/os_process_emitter.rs js_process_emit_exit (f64 code), os_hook_slots.rs js_process_emit_before_exit_pending (i32 `as f64`) |
| `builtins/namespace_calls/statics.rs:process_host_args` | seed | process `workerMessage` source thread: perry-stdlib worker_threads/direct_message.rs deliver_worker_message (`JSValue::number(u64 as f64)`) |
| `builtins/namespace_calls/statics.rs:process_host_args` | seed | process signal listener number: perry-runtime os/signal.rs, the i32 of the signal slot as a double |
| `builtins/namespace_calls/statics.rs:ns_method_inner` | seed | global parseInt/parseFloat/Number as a value call: perry-runtime builtins/numbers.rs js_parse_int, js_parse_float, js_number_coerce (f64) |
| `builtins/namespace_calls/statics.rs:ns_method_inner` | seed | Math namespace calls: codegen math_simple.rs intrinsics; perry-runtime math.rs js_math_* (f64 arithmetic) |
| `builtins/namespace_calls/statics.rs:ns_method_inner` | seed | Number.parseFloat/Number.parseInt: builtins/numbers.rs js_parse_float, js_parse_int (f64) |
| `builtins/namespace_calls/statics.rs:ns_method_inner` | seed | Date.now as a value call: perry-runtime date.rs js_date_now (f64 ms) |
| `builtins/namespace_calls/statics.rs:ns_method_inner` | seed | Date.parse/Date.UTC as a value call: date.rs js_date_parse, js_date_utc (f64) |
| `builtins/namespace_calls/dispatch.rs:call_ns` | seed | Number called as a function: ToNumeric, as ParseInt/ParseFloat/NumberCoerce of gen_rest.rs (js_number_coerce) |
| `builtins/intrinsic/prototype_calls.rs:ARRAY_BOXED_PRIMS` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/intrinsic/prototype_calls.rs:method_on_prim` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/namespace_members/presence.rs:builtin_fn_own_length` | read/map | read: tests or masks the fact, seeds nothing |
| `builtins/namespace_members/presence.rs:builtin_fn_own_length` | read/map | read: tests or masks the fact, seeds nothing |
| `gen.rs:new_observed` | seed | the shared NUM constant node (prim_const[0]); values flowing into it are audited at their own seed rows |
| `gen.rs:register_fn` | seed | `arguments.length`: codegen lowers the argument count `as f64` (sitofp) |
| `gen_call.rs:runtime_extern` | seed | js_iterator_delegate_kind (perry-runtime array/iterator_close.rs): returns a small kind code `as f64` |
| `gen_expr/operators/arithmetic.rs:expr_arithmetic` | seed | `>>>` result: codegen expr/binary.rs lshr + uitofp (f64) |
| `gen_expr/operators/arithmetic.rs:expr_arithmetic` | seed | unary `+`: codegen ToNumber (f64) |
| `gen_expr/literals.rs:expr_literal` | seed | numeric enum member value: an HIR numeric literal, lowered as a double constant |
| `solve.rs:index_has_numeric_key` | read/map | read: tests or masks the fact, seeds nothing |
| `solve.rs:add_tokens_vd` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:birth_interval_sabotage` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:number_range` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:number_range_of` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:tok_arr_rep` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:tok_arr_rep` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:number_rep_of_nodes` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:rep_of` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:rest_probe` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:collect` | read/map | read: tests or masks the fact, seeds nothing |
| `signatures.rs:refusal` | read/map | read: tests or masks the fact, seeds nothing |
| `dump.rs:apply_sabotage` | read/map | read: tests or masks the fact, seeds nothing |
| `records.rs:static_rules` | read/map | read: R3's immediate-field mask (value records), seeds nothing |
| `solve/arr_len.rs:arr_len` | seed | array or typed-array length node (birth `new Array(k)`, rest or construction length): the header length `uitofp` / typedarray/access.rs js_typed_array_length, integer `as f64` |
| `solve/arr_len.rs:arr_len_into` | seed | array length below 2^32 (rule R-LEN): perry-runtime `ArrayHeader.length`, a u32 `uitofp` |
| `solve/arr_len.rs:len_u32_into` | seed | string or typed-array length without intervals: `StringHeader.utf16_len` / `BufferHeader.length`, a u32 `as f64` |
| `solve/arr_len.rs:len_u32_into` | seed | string or typed-array length in [0, 2^32 - 1]: as above |
| `solve/arr_len.rs:elem_index_key` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/chain.rs:super_lookup` | seed | array `.length` through the chain: header length `uitofp` (array/indexing.rs js_array_length -> u32) |
| `solve/fields.rs:field_r` | seed | RegExp `lastIndex` at birth: the Number 0 |
| `solve/fields.rs:num_run_key` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/fields.rs:index_literal` | seed | REQLIT index literal node: a program's integer index literal, a double constant (`Iv::literal`) |
| `solve/native_value.rs:native_this` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:apply_indexed` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:apply_indexed` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:apply_indexed` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:apply_indexed` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:apply_indexed` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:apply_indexed` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:apply_indexed` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/idx_key.rs:apply_idx_key` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/ops.rs:apply_ops` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/ops.rs:apply_ops` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/ops.rs:apply_ops` | seed | numeric result of an arithmetic or `+` operator: codegen expr/binary.rs and expr/unary.rs lower it inline (fadd/fsub/fmul/fdiv, toint32 + sitofp), and the dynamic arm calls perry-runtime value/dynamic_arith.rs js_dynamic_string_or_number_add / dynamic_add_non_plain, which decodes an INT32 operand (`as_int32() as f64`) and returns `a_num + b_num` (f64) |
| `solve/apply/ops.rs:apply_ops` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/ops.rs:apply_ops` | seed | numeric result of an arithmetic or `+` operator: codegen expr/binary.rs and expr/unary.rs lower it inline (fadd/fsub/fmul/fdiv, toint32 + sitofp), and the dynamic arm calls perry-runtime value/dynamic_arith.rs js_dynamic_string_or_number_add / dynamic_add_non_plain, which decodes an INT32 operand (`as_int32() as f64`) and returns `a_num + b_num` (f64) |
| `solve/apply/strings.rs:apply_strings` | seed | numeric result of an arithmetic or `+` operator: codegen expr/binary.rs and expr/unary.rs lower it inline (fadd/fsub/fmul/fdiv, toint32 + sitofp), and the dynamic arm calls perry-runtime value/dynamic_arith.rs js_dynamic_string_or_number_add / dynamic_add_non_plain, which decodes an INT32 operand (`as_int32() as f64`) and returns `a_num + b_num` (f64) |
| `solve/apply/strings.rs:apply_strings` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/strings.rs:apply_strings` | seed | numeric result of an arithmetic or `+` operator: codegen expr/binary.rs and expr/unary.rs lower it inline (fadd/fsub/fmul/fdiv, toint32 + sitofp), and the dynamic arm calls perry-runtime value/dynamic_arith.rs js_dynamic_string_or_number_add / dynamic_add_non_plain, which decodes an INT32 operand (`as_int32() as f64`) and returns `a_num + b_num` (f64) |
| `solve/apply/strings.rs:apply_strings` | read/map | read: tests or masks the fact, seeds nothing |
| `quiet_sites.rs:number` | read/map | read: `number` tests that a key node holds Numbers and nothing else (`key:not-number`), seeds nothing (#14537, quiet sites) |
| `family_reach.rs:primitive` | read/map | read: `primitive` tests whether a primitive load or call may see a Number to mark `Number.prototype` members live (family reach), seeds nothing (#14563, family_reach) |
| `gen/primitives.rs:prim_node` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `gen/primitives.rs:enum_member_prim` | seed | computed enum member: NUM\|STR, not NUM-only (no consumer drops a test) |
| `gen/primitives.rs:enum_member_prim` | seed | numeric enum member: a double constant |
| `gen/primitives.rs:num_literal` | seed | number literal without an interval: a double constant |
| `gen/primitives.rs:num_literal` | seed | number literal with its point interval: a double constant |
| `gen/primitives.rs:math_range` | seed | Math rule result (unary): codegen math intrinsic / js_math_* (f64) |
| `gen/primitives.rs:math_range` | seed | Math rule result (n-ary min/max): codegen logical_collections.rs lower_math_minmax_n (llvm.minimum/maximum) |
| `gen/glue.rs:json_value` | seed | `arrlazy` sabotage arm only (`PERRY_FACTS_SABOTAGE=arrlazy`): a deliberately false Array-of-Numbers claim for the S0 negative control; never seeded in a normal build |
| `gen/glue.rs:runtime_glue` | seed | arrayRecordIndex default: codegen array_record lowering, an i32 counter `sitofp` |
| `gen/glue.rs:runtime_glue` | seed | arrayRecordLength: codegen array_record payload length `uitofp` |
| `gen/glue.rs:runtime_glue` | seed | arrayRecordForUpdate: codegen `mode ? 0 : update` over program Numbers |
| `gen/glue.rs:runtime_glue` | seed | iteratorRestAppend key: the appended index `rest.length`; codegen js_array_push_f64 (array/push_pop.rs), length `as f64` |
| `builtins/loads.rs:realm_value_prim` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/loads.rs:prim_load` | read/map | read: tests or masks the fact, seeds nothing |
| `builtins/members.rs:FUNCTION` | seed | Function.prototype `length` member: as a function in loads_token_reads.rs |
| `builtins/members.rs:ARRAY` | seed | Array.prototype `length` member: as an Array in loads_token_reads.rs |
| `builtins/members.rs:STRING` | seed | String.prototype `length`: string length `as f64` |
| `builtins/members.rs:COLLECTION` | seed | Map/Set `size`: perry-runtime map.rs/set.rs js_map_size/js_set_size, `as f64` |
| `builtins/members.rs:prim_families` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/members.rs:N` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/members.rs:realm_mem` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/native_protocol.rs:native_parent_ctor_named` | seed | EventEmitter `_eventsCount`: 0 at init, then node_stream_event_emitter.rs adjust_events_count (f64 step); a value the program stored is an edge of its own |
| `builtins/native_protocol.rs:native_parent_ctor_named` | seed | EventEmitter `_maxListeners`: NUM\|UNDEF; the validated argument of setMaxListeners; a value the program stored is an edge of its own |
| `builtins/native_protocol.rs:native_parent_ctor_named` | seed | EventEmitter `_` bookkeeping keys without rule EE-INIT: NUM\|UNDEF joined with ⊤ |
| `builtins/effects.rs:prim_bits` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/effects.rs:operand` | seed | integer operand of a declared native effect (RealmOperand::Integer): an i32 literal of the realm manifest, stored as a double |
| `builtins/constructors.rs:new_builtin_ns` | seed | typed-array elements: NUM\|BIGINT, not NUM-only |
| `builtins/string_methods.rs:string_raw` | seed | String.raw segment index: string/raw.rs (`i as f64`) |
| `builtins/string_methods.rs:replacer_arg` | seed | replacer argument: STR\|NUM\|UNDEF, not NUM-only |
| `builtins/string_methods.rs:replace_value` | seed | string replacer offset, UTF-16 position as f64 in perry-runtime string/literal_replace.rs |
| `builtins/string_methods.rs:read_match` | seed | match capture index: modeled internal integer |
| `builtins/string_methods.rs:string_method` | seed | charCodeAt/indexOf/lastIndexOf: perry-runtime string/char_ops.rs js_string_char_code_at, string/slice_ops.rs js_string_index_of/js_string_last_index_of (i32/u16 `as f64`; NaN for charCodeAt out of range = canonical NaN) |
| `builtins/string_methods.rs:string_method` | seed | codePointAt: NUM\|UNDEF; string/char_ops.rs js_string_code_point_at |
| `builtins/string_methods.rs:string_method` | seed | localeCompare: string/compare.rs js_string_locale_compare (-1/0/1 `as f64`) |
| `builtins/string_methods.rs:match_indices` | seed | match `indices` pair: perry-runtime regex/perex_results.rs, span start and end `as f64` |
| `builtins/string_methods.rs:regexp_method` | seed | @@search: RegExp search index `as f64` (string regexp path) |
| `builtins/string_methods.rs:regexp_method` | seed | match record `index`: regex/perex_results.rs, span start `as f64` |
| `builtins/string_methods.rs:split` | seed | split lastIndex: a modeled internal value (spec step), integer |
| `builtins/string_methods.rs:split` | seed | split capture index: modeled internal integer |
| `builtins/string_methods.rs:match_all` | seed | matchAll lastIndex: a modeled internal value (spec step), integer |
| `builtins/collections/function_proto.rs:function_method` | seed | generator resume op code: a small integer the codegen generator step passes `as f64` |
| `builtins/collections/iteration.rs:entry_pairs` | seed | entries() index field: the iteration index `as f64` |
| `builtins/collections/iteration.rs:iterator_method` | seed | callback index: array/iter_methods.rs, `as f64` |
| `builtins/collections/species.rs:construct_into` | seed | constructed length: header length `uitofp` |
| `builtins/collections/species.rs:species_construct` | seed | species length argument: an integer `as f64` |
| `builtins/collections/arrays.rs:array_like_model` | seed | push/pop/shift/unshift/splice new length on array-likes: array/push_pop.rs, array/splice_slice.rs; also above 2^32 a plain double (REVIEW-p3 p4) |
| `builtins/collections/arrays.rs:array_method_at` | seed | index argument/result of the index-walking methods: array/search.rs js_array_indexOf_f64 -> i32, then codegen sitofp |
| `builtins/collections/arrays.rs:array_method_at` | seed | unshift result (with or without spread arguments): the new length, array/push_pop.rs |
| `builtins/collections/arrays.rs:array_method_at` | seed | lastIndexOf/findIndexOf: NUM\|BOOL, not NUM-only |
| `builtins/collections/builtin_objects.rs:bobj_method` | seed | Date getters/valueOf: perry-runtime date.rs js_date_get_* (f64) |
| `builtins/collections/builtin_objects.rs:bobj_method` | seed | Date setters' result: date.rs (f64 time value) |
| `builtins/collections/builtin_objects.rs:bobj_method` | seed | TextEncoder.encode result elements: as gen_rest/web.rs TextEncoder.encode |
| `builtins/collections/builtin_objects.rs:bobj_method` | seed | encodeInto read/written: as gen_rest/web.rs TextEncoder.encodeInto |
| `builtins/collections/builtin_objects.rs:bobj_method` | seed | Timer @@toPrimitive: the timer id `as f64` |
| `builtins/collections/builtin_objects.rs:bobj_method` | seed | DataView get of a non-BigInt kind: perry-runtime buffer/dataview.rs js_data_view_get (f64) |
| `builtins/collections/builtin_objects.rs:worker_method` | seed | worker.terminate() result: NUM\|UNDEF; perry-stdlib worker_threads/worker_pump.rs resolves with the i32 exit code `as f64` |
| `builtins/typed_array_methods.rs:buffer_slice` | seed | buffer length: typedarray/access.rs, integer `as f64` |
| `builtins/typed_array_methods.rs:buffer_view` | seed | Buffer view elements: Uint8 integer `as f64` (typedarray/access.rs) |
| `builtins/typed_array_methods.rs:typed_result` | seed | fresh typed-array elements: NUM\|BIGINT, not NUM-only |
| `builtins/typed_array_methods.rs:method` | seed | typed-array callback index: typedarray/iterate.rs, `as f64` |
| `builtins/typed_array_methods.rs:method` | seed | typed-array element: NUM\|BIGINT, not NUM-only |
| `builtins/typed_array_methods.rs:method` | seed | at(): NUM\|BIGINT\|UNDEF, not NUM-only |
| `builtins/typed_array_methods.rs:method` | seed | indexOf/lastIndexOf/findIndex results: perry-runtime object/native_call_method/typed_array.rs (`js_array_indexOf_jsvalue(..) as f64`, `js_array_last_index_of_jsvalue(..) as f64`), reached from object/typed_array_proto_thunks.rs ta_index_of_thunk / ta_last_index_of_thunk |
| `builtins/typed_array_methods.rs:method` | seed | find/findLast: NUM\|BIGINT\|UNDEF, not NUM-only |
| `builtins/typed_array_methods.rs:method` | seed | other typed-array Number results (length, reduce of numbers...): typedarray/*.rs, f64 |
| `derive/element.rs:key_fact` | read/map | read: tests or masks the fact, seeds nothing |
| `gen_rest/web.rs:web_expr` | seed | TextEncoder.encode result elements: a Uint8Array; typed-array element reads canonicalize (perry-runtime typedarray/access.rs; REVIEW-p3 t4/t5) |
| `gen_rest/web.rs:web_expr` | seed | TextEncoder.encodeInto `read`/`written`: perry-runtime text.rs, counts `as f64` |
| `gen_rest/builtin_objects.rs:expr_rest_builtin_objects` | seed | typed-array view elements (shared buffer): typed-array reads canonicalize NaN (typedarray/access.rs; t4/t5) |
| `gen_rest/builtin_objects.rs:expr_rest_builtin_objects` | seed | typed-array elements: as above |
| `gen_rest/builtin_objects.rs:expr_rest_builtin_objects` | seed | scalar controls of a generator instance: NUM\|BOOL, not NUM-only; codegen boxed_vars.rs i32/i1 slots, compiler-owned |
| `gen_rest/builtin_objects.rs:expr_rest_builtin_objects` | seed | crypto.subtle.digest bytes: a Uint8Array of perry-stdlib webcrypto/util.rs alloc_uint8array_from_slice, elements u8 `as f64` |
| `gen_rest/nodes.rs:typed_array_new` | seed | typed-array elements: NUM\|BIGINT, not NUM-only |
| `gen_rest/collections.rs:expr_rest_collections` | seed | push(...spread) new length: array/push_pop.rs, `as f64` |
| `gen_rest/collections.rs:expr_rest_collections` | seed | copyWithin operand ToNumber: operand conversion, not a value the program reads |
| `gen_rest/collections.rs:expr_rest_collections` | seed | copyWithin end operand ToNumber: as above |
| `gen_rest/collections.rs:expr_rest_collections` | seed | groupBy callback index: perry-runtime object/groupby.rs passes the index `as f64` |
| `gen_rest/collections.rs:expr_rest_collections` | seed | Array.from callback index: perry-runtime array iteration passes the index `as f64` |
| `canonical_numbers.rs:collect` | read/map | read: tests or masks the fact, seeds nothing (P3 B1's element-value test) |
| `canonical_numbers.rs:collect` | read/map | read: tests or masks the fact, seeds nothing (P3 B1's element-value test) |
| `zero_sign.rs:solve` | read/map | read: a node holding Numbers whose uses the generator does not see is a zero-sign seed; seeds nothing (PR D) |
| `zero_sign.rs:solve` | read/map | read: counts the tolerated Number nodes; seeds nothing (PR D) |
| `value_kinds.rs:node_kinds` | read/map | map: the NUM prim bit to the NUMBER kind of the check mode; seeds nothing |
| `solve/escape.rs:mark_hard_effects` | seed | B1-exposed typed-array elements: NUM\|BIGINT, not NUM-only |
| `solve/fixpoint.rs:solve_fixpoint` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/fixpoint.rs:solve_fixpoint` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/json_rt.rs:json_rt_prims` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/json_rt.rs:json_rt_prims` | seed | JSON round trip of a Number: NUM\|NULL (non-finite serializes as `null`), not NUM-only; the parsed number is built by perry-runtime json/parse_api.rs js_json_parse as `JSValue::number` (f64) |
| `solve/own_read.rs:prim_own_load` | seed | own `length` of a String primitive: string length `as f64` |
| `solve/own_read.rs:enum_read_prim` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `solve/range_inputs.rs:to_number_range` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/range_inputs.rs:to_number_range` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/range_inputs.rs:range_input` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/store.rs:typed_array_elem_prim` | seed | Buffer element reads: Uint8 integer `as f64` (typedarray/access.rs) |
| `solve/store.rs:typed_array_elem_prim` | seed | non-BigInt typed-array element reads: typed-array reads canonicalize NaN (typedarray/access.rs; t4/t5) |
| `solve/store.rs:typed_array_elem_prim` | seed | typed-array element of an unknown kind: NUM\|BIGINT, not NUM-only |
| `solve/store.rs:typed_array_elem_prim` | seed | element of a template the model does not keep: NUM\|BIGINT, not NUM-only |
| `solve/strs.rs:key_entry_shapes` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs.rs:no_frac_number` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs.rs:int_operand` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs.rs:int_operand` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs.rs:str_index` | seed | indexOf/lastIndexOf over constant ASCII strings: string/slice_ops.rs js_string_index_of/js_string_last_index_of (i32 `as f64`) |
| `builtins/accessor_lookup.rs:annexb_lookup_prim` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/methods.rs:prim_method` | read/map | read: tests or masks the fact, seeds nothing |
| `builtins/methods.rs:prim_method` | seed | primitive constructor called as a function: NUM\|STR\|BOOL\|BIGINT\|SYMBOL, not NUM-only |
| `builtins/methods.rs:WRAPPED` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/methods.rs:wrapper_kind` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/object_statics.rs:value_call` | seed | Object.groupBy callback index: perry-runtime object/groupby.rs passes the index `as f64` |
| `builtins/realm_shapes.rs:prim_kind` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `derive/dispatch/builtin.rs:numeric_results` | read/map | read: tests or masks the fact, seeds nothing |
| `derive/dispatch/builtin.rs:namespace_fast` | read/map | read: tests or masks the fact, seeds nothing |
| `derive/dispatch/builtin.rs:namespace_fast` | read/map | read: tests or masks the fact, seeds nothing |
| `derive/dispatch/builtin.rs:certify` | read/map | read: tests or masks the fact, seeds nothing |
| `derive/native_member.rs:native_member` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `model/key_shape.rs:number_key_store` | read/map | read: tests or masks the fact, seeds nothing |
| `shadow_writes.rs:shadow_writes` | read/map | read: tests or masks the fact, seeds nothing |
| `summary/vals.rs:called_val` | read/map | read: tests or masks the fact, seeds nothing |
| `trunc_locals.rs:number_interval` | read/map | read: tests or masks the fact, seeds nothing |
| `host/effects.rs:global_load` | seed | a provider global the host-surface manifest declares a Number data property (HOSTSURF §2.1): the provider runtime stores it as a plain double; NUM only under a loaded manifest |
| `builtins/buffer_statics.rs:buffer_static_call` | seed | Buffer.byteLength/compare: perry-runtime buffer/query.rs js_buffer_byte_length_value (i32 `as f64`), buffer/cmp.rs js_buffer_compare_values (`f64::from(i32)`) |
| `builtins/buffer_statics.rs:elements` | seed | elements of a Buffer a static returns: Uint8 integer `as f64` (typedarray/access.rs) |
| `builtins/intrinsic/receivers.rs:primitive_this_prim` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/loads_token_reads.rs:tok_read` | seed | global `NaN`/`Infinity`/`undefined`: NUM\|UNDEF; the constants are canonical doubles |
| `builtins/loads_token_reads.rs:tok_read` | seed | global `NaN`/`Infinity` (non-writable, non-configurable): canonical doubles (perry-runtime global_this/populate.rs) |
| `builtins/loads_token_reads.rs:tok_read` | seed | function `length`: closure arity `as f64`; joined with own fields (REVIEW-p3 D2.1) |
| `builtins/loads_token_reads.rs:tok_read` | seed | class `length`: constructor arity `as f64` |
| `builtins/loads_token_reads.rs:tok_read` | seed | Array `length`: header length `uitofp` / array/indexing.rs js_array_length |
| `builtins/loads_token_reads.rs:tok_read` | seed | array computed key: UNDEF\|NUM plus the chain members, not NUM-only |
| `builtins/loads_token_reads.rs:tok_read` | seed | Buffer `offset` getter: the byteOffset, typedarray/access.rs integer `as f64` |
| `builtins/loads_token_reads.rs:tok_read` | seed | `.byteOffset` (B1-exposed): typedarray/access.rs, integer `as f64` |
| `builtins/loads_token_reads.rs:tok_read` | seed | buffer `size`/`length`/`byteLength`/`byteOffset`: typedarray/access.rs js_typed_array_length, integer `as f64` |
| `builtins/namespace_calls/statics/typed_array_from.rs:typed_array_from` | seed | TypedArray.from map-callback index: perry-runtime global_this/bigint_promise.rs typed_array_from_thunk (`k as f64`) |
| `builtins/namespace_calls/statics/typed_array_from.rs:typed_array_from` | seed | TypedArray.from/of elements: NUM\|BIGINT, not NUM-only |
| `builtins/native_protocol/globals_ee.rs:event_emitter_method` | seed | listenerCount: perry-runtime node_stream_event_emitter.rs, a count `as f64` |
| `builtins/native_protocol/globals_ee.rs:event_emitter_method` | seed | getMaxListeners default: node_stream_event_emitter.rs stream_max_listeners (f64); a defined `_maxListeners` of any type reaches the result apart (`program_events_max`) |
| `builtins/program_events.rs:fresh_events` | seed | `_eventsCount` of a fresh map: the Number 0 |
| `builtins/program_events.rs:program_events_add` | seed | `_eventsCount` step operand: the Number 1 of adjust_events_count |
| `builtins/program_events.rs:program_events_remove` | seed | `_eventsCount` after a removal: node_stream_event_emitter.rs adjust_events_count (f64 step) |
| `builtins/program_events.rs:program_events_remove` | seed | position of a removed listener: node_stream_event_emitter.rs remove_listener, an f64 index |
| `builtins/program_events.rs:once_wrapper` | seed | once wrapper `length`: the Number 0 of node_stream_event_emitter.rs once_wrap's layout |
| `builtins/stack.rs:stack_frame_result` | seed | CallSite getLineNumber/getColumnNumber/getPosition: perry-runtime error.rs callsite_zero (0.0) |
| `derive/absence/ta_key.rs:ta_key_miss` | read/map | read: tests or masks the fact, seeds nothing |
| `gen/narrow/typeof_da.rs:typeof_local_mask` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `gen/narrow_implications.rs:bound_node` | seed | narrowing bound node: an interval-only node over program Numbers; no runtime value |
| `gen/narrow_implications.rs:bound_node` | seed | narrowing bound node: an interval-only node over program Numbers; no runtime value |
| `gen/narrow_implications.rs:bound_node` | seed | narrowing bound node: an interval-only node over program Numbers; no runtime value |
| `gen/narrow_implications.rs:presence_cons` | seed | indexOf/includes element index (rule R-IDX-MEMBER): modeled internal integer |
| `gen_rest/ui_row.rs:ui_row_call` | seed | perry/ui F64 row: NUM joined with native and held values, not NUM-only; codegen lower_call/ui_tables.rs returns the double unchanged |
| `gen_rest/ui_row.rs:ui_row_call` | seed | perry/ui I64AsF64 row: codegen lower_call/ui_tables.rs `sitofp` |
| `gen_rest/ui_row.rs:ui_row_call` | seed | perry/ui Void row: NUM\|UNDEF; codegen gives the literal 0.0 |
| `gen_rest/ui_row.rs:ui_cb_arg` | seed | Number argument of a perry/ui callback (CbArg::Num): the UI crates pass an f64 |
| `host/instance_own.rs:own_values` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `imported_consts.rs:IN_WORD` | read/map | read: tests or masks the fact, seeds nothing |
| `int_webs.rs:solve` | read/map | read: tests or masks the fact, seeds nothing |
| `int_webs.rs:solve` | read/map | read: tests or masks the fact, seeds nothing |
| `native_abi.rs:native_bytes` | seed | bytes a native library returns: a Uint8Array, elements u8 `as f64` (typedarray/access.rs) |
| `native_abi.rs:native_call` | seed | index of a native write into a program's Number array: modeled internal integer |
| `native_abi.rs:native_call` | seed | element of a native write: NUM\|BIGINT, not NUM-only |
| `native_abi.rs:native_call` | seed | Number payload of a native promise: the scalar types of perry program_facts.rs native_signature, settled as a JS number |
| `native_abi.rs:native_call` | seed | Number result of a native library: codegen lower_call/extern_func.rs, integers `sitofp`/`uitofp`, f32/f64 through canonicalize_lane_f32/canonicalize_lane_f64 |
| `owner_writes.rs:element_store` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/filters/narrow.rs:apply_declared_arm` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/filters/narrow.rs:apply_narrow` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/filters/narrow.rs:apply_narrow` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/filters/narrow.rs:apply_narrow` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/filters/narrow.rs:apply_narrow` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/filters/narrow.rs:apply_narrow` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/filters/narrow.rs:prim_vals` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `solve/apply/filters/narrow.rs:typeof_value` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `solve/define.rs:define_shaped_key` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/descriptor.rs:descriptor_keys` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/descriptor.rs:descriptor_data` | seed | own `length` of a function or class as a descriptor value: the arity `as f64` |
| `solve/index_copy.rs:slice_start` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/index_copy.rs:slice_start` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs_keys.rs:excl_parts` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs_keys.rs:one_int_point` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs_keys.rs:str_at_index` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs_keys.rs:str_at_index` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/typed_stores.rs:quiet_ta_store_key` | read/map | read: tests or masks the fact, seeds nothing |
| `summary/for_in.rs:prim_keys_known` | read/map | read: tests or masks the fact, seeds nothing |
| `summary/for_in.rs:prim_keys_known` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `toint_uses.rs:candidate` | read/map | read: tests or masks the fact, seeds nothing |
| `toint_uses.rs:candidate` | read/map | read: tests or masks the fact, seeds nothing |
| `toint_uses.rs:candidate` | read/map | read: tests or masks the fact, seeds nothing |

## INT32-box producers claimed by code comments (CWN, P3 B1)
Two runtime comments claimed live INT32-tagged Number producers. Neither is live: no code path writes an INT32 word for
a Number, and the comments were stale (fixed in P3 B1).

| comment | code proof | running proof (qb9, main dda8f1e84 vs node 26.8.1) |
|---|---|---|
| claim at `perry-runtime/src/closure/dispatch/value_call.rs:410` "V8 supplies INT32-tagged numbers" | The V8 embedding (perry-jsruntime) was removed in #1696. `js_create_callback` is now only a stub that returns `undefined` (`closure/v8_stubs.rs:232`, and the weak Mach-O definition at :103), so nothing reaches `js_closure_v8_callback` with V8 values. The other entry, `js_closure_call_array`, is called by perry-ffi `Closure::call` (args are `JsValue`s, and `from_int32` is `n as f64`) and by ext-http (array elements). | `v8.deserialize(v8.serialize(5))`, an array `[5, -7, 0, 2147483647]` and an object `{a: 5, b: {c: 5}}`: `Object.is(x, 5)`, `x === 5`, `typeof x`, `x + 0.5` and the `Float64Array` round trip all match node. Raw bits: `v8_serde_canonical_tests.rs` asserts that a wire int32 (`'I'` + zigzag) deserializes to exactly `(n as f64).to_bits()` (`v8_serde.rs:727 int_to_value` is `v as f64`). |
| claim at `perry-runtime/src/json/stringify_scalars.rs:33` "Integer columns from the sqlite binding" | All sqlite integer readers return `JSValue::number(n as f64)`: node:sqlite `bind.rs:400 node_sqlite_integer_value`; user-function arguments `sqlite_callbacks.rs:124 integer_value_checked`; bun:sqlite and better `bind.rs:18 sqlite_value_to_jsvalue`; the ext crate `perry-ext-better-sqlite3/src/lib.rs:90` via perry-ffi `from_int32` = `n as f64`. | node:sqlite `INTEGER` rows (5, -7, 2147483647) through `.all()` and `.get()`: all checks match node. Raw bits: the `bind.rs` test `integer_columns_are_raw_double_numbers` asserts `(n as f64).to_bits()` for both `sqlite_value_to_jsvalue` and `node_sqlite_integer_value`. |
