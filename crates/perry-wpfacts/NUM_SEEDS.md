# NUM seed audit (P3 B1, REVIEW-p3 D2)

Every non-test use of `prim::NUM` in perry-wpfacts, one row each. A **seed** puts NUM into a node; its citation names the runtime function or the codegen lowering that produces the value, which must be a plain double (canonical IEEE, never a NaN-boxed tag). A **read/map** row tests the fact or maps a family to its prims and seeds nothing.

There are no non-test callers of `JSValue::int32` in perry-runtime or perry-stdlib. So every runtime Number below is built by `JSValue::number` / `as f64` / f64 arithmetic. Raw-bits ingress (v8.deserialize, bun:ffi f64/f32) is not modeled by wpfacts (those values are ⊤) and is fixed separately (lane NANB).

`tests/num_seeds_audit.rs` fails when the per-file count of `prim::NUM` uses differs from this table, so a new seed cannot land without a row.

| file:line | kind | value and producer |
|---|---|---|
| `derive/template/facts.rs:25` | read/map | read: tests or masks the fact, seeds nothing |
| `gen_rest.rs:275` | seed | native-module `array.push` new length: perry-runtime array/push_pop.rs js_array_push_f64 (length re-read, `as f64`) |
| `gen_rest.rs:287` | seed | native-module receiver method count: perry-runtime returns `as f64` (gen_rest.rs:281 comment); NUM joined with the call's own result node |
| `gen_rest.rs:557` | seed | `os.userInfo({ encoding: "buffer" })` text field bytes: a Buffer element read, perry-runtime buffer (u8 `as f64`) |
| `gen_rest.rs:568` | seed | `os.userInfo({ encoding: "buffer" })` `uid` / `gid`: perry-runtime os.rs js_os_user_info_impl (`as f64`) |
| `gen_rest.rs:824` | seed | Expr::DateNow: perry-runtime date.rs js_date_now (f64 ms) |
| `gen_rest.rs:828` | seed | Expr::DateParse: perry-runtime date.rs js_date_parse (f64, NaN on failure = canonical f64 NaN) |
| `gen_rest.rs:835` | seed | Expr::DateUtc: perry-runtime date.rs js_date_utc (f64) |
| `gen_rest.rs:896` | seed | HIR Math intrinsics (prim_kids): codegen expr/math_simple.rs (llvm.*.f64) and perry-runtime math.rs js_math_* (f64 arithmetic) |
| `gen_rest.rs:917` | seed | `math_range` result (ToNumber of a Math operand): codegen expr/dispatch.rs lower_math_operand / js_number_coerce (f64) |
| `gen_rest.rs:924` | seed | ParseInt/ParseFloat/NumberCoerce: perry-runtime builtins/numbers.rs js_parse_int, js_parse_float, js_number_coerce (f64) |
| `gen_rest.rs:941` | seed | `+x` / ToNumber helper result: codegen unary lowering (fadd 0 / js_number_coerce, f64) |
| `builtins/intrinsic/prototype_calls.rs:104` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/namespace_calls/statics/timers.rs:55` | seed | timers: ret_tok(timer) + NUM, so NUM\|timer object, never NUM-only. The NUM bit is a spurious over-approximation (REVIEW-p3 D2.5) |
| `builtins/namespace_calls/statics/array_from.rs:25` | seed | Array.from map-callback index: perry-runtime array iteration passes the index `as f64` |
| `builtins/namespace_calls/statics/array_from.rs:65` | seed | Array.from `this` length: NUM\|UNDEF |
| `builtins/namespace_calls/statics.rs:476` | seed | Math namespace calls: codegen math_simple.rs intrinsics; perry-runtime math.rs js_math_round/js_math_trunc/js_math_sign/js_math_log1p/js_math_random (f64 arithmetic). Split per member at B1 |
| `builtins/namespace_calls/statics.rs:319` | seed | global parseInt/parseFloat/Number as a value call: as gen_rest.rs:924 (js_parse_int, js_parse_float, js_number_coerce) |
| `builtins/namespace_calls/statics.rs:486` | seed | Number.parseFloat/Number.parseInt: as gen_rest.rs:924 (js_parse_float, js_parse_int) |
| `builtins/namespace_calls/statics.rs:622` | seed | Date.now as a value call: as gen_rest.rs:824 (date.rs js_date_now) |
| `builtins/namespace_calls/statics.rs:625` | seed | Date.parse/Date.UTC as a value call: as gen_rest.rs:828 and gen_rest.rs:835 (date.rs js_date_parse, js_date_utc) |
| `builtins/namespace_calls/dispatch.rs:103` | seed | Number called as a function: ToNumeric, as gen_rest.rs:924 (js_number_coerce) |
| `builtins/intrinsic/prototype_calls.rs:9` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/intrinsic/prototype_calls.rs:38` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/namespace_members/presence.rs:126` | read/map | read: tests or masks the fact, seeds nothing |
| `builtins/namespace_members/presence.rs:131` | read/map | read: tests or masks the fact, seeds nothing |
| `gen.rs:745` | seed | the shared NUM constant node (prim_const[0]); values flowing into it are audited at their own seed rows |
| `gen.rs:1374` | seed | `arguments.length`: codegen lowers the argument count `as f64` (sitofp) |
| `gen_call.rs:404` | seed | native-library extern with a numeric result descriptor: codegen lower_call/extern_func.rs returns a double (i64/i32 results `sitofp`) |
| `gen_call.rs:1406` | seed | js_iterator_delegate_kind (perry-runtime array/iterator_close.rs): returns a small kind code `as f64` |
| `gen_expr/operators/arithmetic.rs:133` | seed | `>>>` result: codegen expr/binary.rs lshr + uitofp (f64) |
| `gen_expr/operators/arithmetic.rs:143` | seed | unary `+`: codegen ToNumber (f64) |
| `gen_expr/literals.rs:115` | seed | numeric enum member value: an HIR numeric literal, lowered as a double constant |
| `solve.rs:78` | read/map | read: tests or masks the fact, seeds nothing |
| `solve.rs:341` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:521` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:554` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:855` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:874` | read/map | read: `number_range_of` refuses an instance copy that may hold anything but a Number, seeds nothing (#14524, binding facts read off the shared node and its summary instance copies) |
| `bindings.rs:1131` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:1132` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:1193` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:1220` | read/map | read: tests or masks the fact, seeds nothing |
| `bindings.rs:1348` | read/map | read: tests or masks the fact, seeds nothing (I32 at rest: a Number field's rep) |
| `bindings.rs:1501` | read/map | read: tests or masks the fact, seeds nothing (I32 at rest: the `# rest` probe) |
| `signatures.rs:563` | read/map | read: tests or masks the fact, seeds nothing |
| `dump.rs:640` | read/map | read: tests or masks the fact, seeds nothing |
| `records.rs:557` | read/map | read: R3's immediate-field mask (value records), seeds nothing |
| `solve/arr_len.rs:84` | seed | array or typed-array length node (birth `new Array(k)` or construction length): the header length `uitofp` / typedarray/access.rs js_typed_array_length, integer `as f64` |
| `solve/arr_len.rs:520` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/chain.rs:297` | seed | array `.length` through the chain: header length `uitofp` (array/indexing.rs js_array_length -> u32) |
| `solve/fields.rs:236` | seed | RegExp `lastIndex` at birth: the Number 0 |
| `solve/fields.rs:1148` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/fields.rs:1358` | seed | REQLIT index literal node: a program's integer index literal, a double constant (`Iv::literal`) |
| `solve/native_value.rs:496` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/loads.rs:211` | seed | a String's own property values (Object.values/getOwnPropertyDescriptors): STR\|NUM, not NUM-only; its `length` is the string length `as f64` |
| `solve/apply/loads.rs:224` | seed | a function's own `name`/`length` values: STR\|NUM, not NUM-only; `length` is the closure arity `as f64` |
| `solve/apply/loads.rs:239` | seed | a RegExp's own `lastIndex` value: the Number 0 at birth, then the integer perry-runtime regex exec writes back `as f64` |
| `solve/apply/keyed/indexed.rs:30` | read/map | read: an index store keeps no hole only when its key node is Number-only (`Cons::IndexKept` vs `Cons::IndexHole`), seeds nothing (#14504, in-bounds index stores) |
| `solve/apply/keyed/indexed.rs:70` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:96` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:120` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:126` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/indexed.rs:197` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/keyed/idx_key.rs:86` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/ops.rs:50` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/ops.rs:51` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/ops.rs:129` | seed | numeric result of an arithmetic or `+` operator: codegen expr/binary.rs and expr/unary.rs lower it inline (fadd/fsub/fmul/fdiv, toint32 + sitofp), and the dynamic arm calls perry-runtime value/dynamic_arith.rs js_dynamic_string_or_number_add / dynamic_add_non_plain, which decodes an INT32 operand (`as_int32() as f64`) and returns `a_num + b_num` (f64) |
| `solve/apply/ops.rs:145` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/ops.rs:146` | seed | numeric result of an arithmetic or `+` operator: codegen expr/binary.rs and expr/unary.rs lower it inline (fadd/fsub/fmul/fdiv, toint32 + sitofp), and the dynamic arm calls perry-runtime value/dynamic_arith.rs js_dynamic_string_or_number_add / dynamic_add_non_plain, which decodes an INT32 operand (`as_int32() as f64`) and returns `a_num + b_num` (f64) |
| `solve/apply/strings.rs:26` | seed | numeric result of an arithmetic or `+` operator: codegen expr/binary.rs and expr/unary.rs lower it inline (fadd/fsub/fmul/fdiv, toint32 + sitofp), and the dynamic arm calls perry-runtime value/dynamic_arith.rs js_dynamic_string_or_number_add / dynamic_add_non_plain, which decodes an INT32 operand (`as_int32() as f64`) and returns `a_num + b_num` (f64) |
| `solve/apply/strings.rs:32` | seed | numeric result of an arithmetic or `+` operator: codegen expr/binary.rs and expr/unary.rs lower it inline (fadd/fsub/fmul/fdiv, toint32 + sitofp), and the dynamic arm calls perry-runtime value/dynamic_arith.rs js_dynamic_string_or_number_add / dynamic_add_non_plain, which decodes an INT32 operand (`as_int32() as f64`) and returns `a_num + b_num` (f64) |
| `solve/apply/strings.rs:42` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/apply/strings.rs:43` | seed | numeric result of an arithmetic or `+` operator: codegen expr/binary.rs and expr/unary.rs lower it inline (fadd/fsub/fmul/fdiv, toint32 + sitofp), and the dynamic arm calls perry-runtime value/dynamic_arith.rs js_dynamic_string_or_number_add / dynamic_add_non_plain, which decodes an INT32 operand (`as_int32() as f64`) and returns `a_num + b_num` (f64) |
| `solve/apply/strings.rs:77` | read/map | read: tests or masks the fact, seeds nothing |
| `quiet_sites.rs:136` | read/map | read: `number` tests that a key node holds Numbers and nothing else (`key:not-number`), seeds nothing (#14537, quiet sites) |
| `family_reach.rs:521` | read/map | read: `primitive` tests whether a primitive load or call may see a Number to mark `Number.prototype` members live (family reach), seeds nothing (#14563, family_reach) |
| `gen/primitives.rs:64` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `gen/primitives.rs:102` | seed | computed enum member: NUM\|STR, not NUM-only (no consumer drops a test) |
| `gen/primitives.rs:103` | seed | numeric enum member: a double constant |
| `gen/primitives.rs:122` | seed | number literal without an interval: a double constant |
| `gen/primitives.rs:133` | seed | number literal with its point interval: a double constant |
| `gen/primitives.rs:234` | seed | Math rule result (unary): codegen math intrinsic / js_math_* (f64) |
| `gen/primitives.rs:241` | seed | Math rule result (n-ary min/max): codegen logical_collections.rs lower_math_minmax_n (llvm.minimum/maximum) |
| `gen/narrow.rs:1513` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `gen/narrow.rs:1638` | seed | narrowing bound node: an interval-only node over program Numbers; no runtime value |
| `gen/glue.rs:205` | seed | `arrlazy` sabotage arm only (`PERRY_FACTS_SABOTAGE=arrlazy`): a deliberately false Array-of-Numbers claim for the S0 negative control; never seeded in a normal build |
| `gen/glue.rs:302` | seed | arrayRecordIndex default: codegen array_record lowering, an i32 counter `sitofp` |
| `gen/glue.rs:304` | seed | arrayRecordLength: codegen array_record payload length `uitofp` |
| `gen/glue.rs:307` | seed | arrayRecordForUpdate: codegen `mode ? 0 : update` over program Numbers |
| `gen/glue.rs:451` | seed | iteratorRestAppend key: the appended index `rest.length`; codegen js_array_push_f64 (array/push_pop.rs), length `as f64` |
| `builtins/loads.rs:467` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/loads.rs:1276` | seed | global `NaN`/`Infinity`/`undefined`: NUM\|UNDEF; the constants are canonical doubles |
| `builtins/loads.rs:1384` | seed | global `NaN`/`Infinity` (non-writable, non-configurable): canonical doubles (perry-runtime global_this/populate.rs) |
| `builtins/loads.rs:1671` | seed | function `length`: closure arity `as f64`; joined with own fields (REVIEW-p3 D2.1) |
| `builtins/loads.rs:1722` | seed | class `length`: as above |
| `builtins/loads.rs:1727` | seed | Array `length`: header length `uitofp` / array/indexing.rs js_array_length |
| `builtins/loads.rs:1731` | seed | array computed key: UNDEF\|NUM plus a function token, not NUM-only |
| `builtins/loads.rs:1790` | seed | Buffer `offset` getter: the byteOffset, typedarray/access.rs integer `as f64` |
| `builtins/loads.rs:1812` | seed | `.byteOffset` (B1-exposed): typedarray/access.rs, integer `as f64` |
| `builtins/loads.rs:1817` | seed | buffer `size`/`length`/`byteLength`/`byteOffset`: typedarray/access.rs js_typed_array_length, integer `as f64` |
| `builtins/members.rs:81` | seed | Function.prototype `length` member: as loads.rs:1671 |
| `builtins/members.rs:114` | seed | Array.prototype `length` member: as loads.rs:1727 |
| `builtins/members.rs:150` | seed | String.prototype `length`: string length `as f64` |
| `builtins/members.rs:245` | seed | Map/Set `size`: perry-runtime map.rs/set.rs js_map_size/js_set_size, `as f64` |
| `builtins/members.rs:400` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/members.rs:752` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/members.rs:981` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/members.rs:1733` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/native_protocol.rs:109` | seed | EventEmitter `_` bookkeeping keys: NUM\|UNDEF |
| `builtins/native_protocol.rs:2315` | seed | EventEmitter listenerCount/getMaxListeners: perry-runtime event emitter counts `as f64` |
| `builtins/effects.rs:597` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/constructors.rs:286` | seed | typed-array elements: NUM\|BIGINT, not NUM-only |
| `builtins/string_methods.rs:144` | seed | String.raw segment index: modeled internal integer |
| `builtins/string_methods.rs:223` | seed | replacer argument: STR\|NUM\|UNDEF, not NUM-only |
| `builtins/string_methods.rs:283` | seed | string replacer offset, UTF-16 position as f64 in perry-runtime string/literal_replace.rs |
| `builtins/string_methods.rs:251` | seed | match capture index: modeled internal integer |
| `builtins/string_methods.rs:404` | seed | charCodeAt/indexOf/lastIndexOf: perry-runtime string/char_ops.rs js_string_char_code_at, string/slice_ops.rs js_string_index_of/js_string_last_index_of (i32/u16 `as f64`; NaN for charCodeAt out of range = canonical NaN) |
| `builtins/string_methods.rs:405` | seed | codePointAt: NUM\|UNDEF; string/char_ops.rs js_string_code_point_at |
| `builtins/string_methods.rs:601` | seed | localeCompare: string/compare.rs js_string_locale_compare (-1/0/1 `as f64`) |
| `builtins/string_methods.rs:737` | seed | @@search: RegExp search index `as f64` (string regexp path) |
| `builtins/string_methods.rs:748` | seed | match record `index`: regexp match index `as f64` |
| `builtins/string_methods.rs:826` | seed | split lastIndex: a modeled internal value (spec step), integer |
| `builtins/string_methods.rs:842` | seed | split capture index: modeled internal integer |
| `builtins/collections/function_proto.rs:341` | seed | generator resume op code: a small integer the codegen generator step passes `as f64` |
| `builtins/collections/iteration.rs:113` | seed | entries() index field: the iteration index `as f64` |
| `builtins/collections/iteration.rs:134` | seed | callback index: array/iter_methods.rs, `as f64` |
| `builtins/collections/species.rs:241` | seed | constructed length: header length `uitofp` |
| `builtins/collections/species.rs:261` | seed | species length argument: an integer `as f64` |
| `builtins/collections/arrays.rs:136` | seed | push/pop/shift/unshift/splice new length on array-likes: array/push_pop.rs, array/splice_slice.rs; also above 2^32 a plain double (REVIEW-p3 p4) |
| `builtins/collections/arrays.rs:295` | seed | index argument/result of the index-walking methods: array/search.rs js_array_indexOf_f64 -> i32, then codegen sitofp |
| `builtins/collections/arrays.rs:369` | seed | unshift result (with or without spread arguments): the new length, array/push_pop.rs |
| `builtins/collections/arrays.rs:523` | seed | lastIndexOf/findIndexOf: NUM\|BOOL, not NUM-only |
| `builtins/collections/builtin_objects.rs:255` | seed | Date getters/valueOf: perry-runtime date.rs js_date_get_* (f64) |
| `builtins/collections/builtin_objects.rs:283` | seed | Date setters' result: date.rs (f64 time value) |
| `builtins/collections/builtin_objects.rs:388` | seed | TextEncoder.encode result elements: as gen_rest/web.rs:36 |
| `builtins/collections/builtin_objects.rs:395` | seed | encodeInto read/written: as gen_rest/web.rs:51 |
| `builtins/collections/builtin_objects.rs:413` | seed | Timer @@toPrimitive: the timer id `as f64` |
| `builtins/collections/builtin_objects.rs:539` | seed | DataView get of a non-BigInt kind: perry-runtime buffer/dataview.rs js_data_view_get (f64) |
| `builtins/typed_array_methods.rs:72` | seed | buffer length: typedarray/access.rs, integer `as f64` |
| `builtins/typed_array_methods.rs:95` | seed | Buffer view elements: Uint8 integer `as f64` (typedarray/access.rs) |
| `builtins/typed_array_methods.rs:130` | seed | fresh typed-array elements: NUM\|BIGINT, not NUM-only |
| `builtins/typed_array_methods.rs:145` | seed | typed-array callback index: typedarray/iterate.rs, `as f64` |
| `builtins/typed_array_methods.rs:147` | seed | typed-array element: NUM\|BIGINT, not NUM-only |
| `builtins/typed_array_methods.rs:167` | seed | at(): NUM\|BIGINT\|UNDEF, not NUM-only |
| `builtins/typed_array_methods.rs:196` | seed | indexOf/lastIndexOf/findIndex results: perry-runtime object/native_call_method/typed_array.rs (`js_array_indexOf_jsvalue(..) as f64`, `js_array_last_index_of_jsvalue(..) as f64`), reached from object/typed_array_proto_thunks.rs ta_index_of_thunk / ta_last_index_of_thunk |
| `builtins/typed_array_methods.rs:229` | seed | find/findLast: NUM\|BIGINT\|UNDEF, not NUM-only |
| `builtins/typed_array_methods.rs:230` | seed | other typed-array Number results (length, reduce of numbers...): typedarray/*.rs, f64 |
| `derive/element.rs:145` | read/map | read: tests or masks the fact, seeds nothing |
| `gen_rest/web.rs:36` | seed | TextEncoder.encode result elements: a Uint8Array; typed-array element reads canonicalize (perry-runtime typedarray/access.rs; REVIEW-p3 t4/t5) |
| `gen_rest/web.rs:51` | seed | TextEncoder.encodeInto `read`/`written`: perry-runtime text.rs, counts `as f64` |
| `gen_rest/builtin_objects.rs:544` | seed | typed-array view elements (shared buffer): typed-array reads canonicalize NaN (typedarray/access.rs; t4/t5) |
| `gen_rest/builtin_objects.rs:585` | seed | typed-array elements: as above |
| `gen_rest/nodes.rs:51` | seed | typed-array elements: NUM\|BIGINT, not NUM-only |
| `gen_rest/collections.rs:44` | seed | push(...spread) new length: array/push_pop.rs, `as f64` |
| `gen_rest/collections.rs:99` | seed | copyWithin operand ToNumber: operand conversion, not a value the program reads |
| `gen_rest/collections.rs:104` | seed | copyWithin end operand ToNumber: as above |
| `gen_rest/collections.rs:120` | seed | callback index argument: perry-runtime array/iter_methods.rs passes the index `as f64` |
| `gen_rest/collections.rs:264` | seed | groupBy callback index: as above |
| `gen_rest/collections.rs:325` | seed | callback index (from/forEach): as above |
| `canonical_numbers.rs:92` | read/map | read: tests or masks the fact, seeds nothing (P3 B1's element-value test) |
| `canonical_numbers.rs:93` | read/map | read: tests or masks the fact, seeds nothing (P3 B1's element-value test) |
| `zero_sign.rs:482` | read/map | read: a node holding Numbers whose uses the generator does not see is a zero-sign seed; seeds nothing (PR D) |
| `zero_sign.rs:589` | read/map | read: counts the tolerated Number nodes; seeds nothing (PR D) |
| `value_kinds.rs:87` | read/map | map: the NUM prim bit to the NUMBER kind of the check mode; seeds nothing |
| `solve/escape.rs:1744` | seed | B1-exposed typed-array elements: NUM\|BIGINT, not NUM-only |
| `solve/fixpoint.rs:266` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/fixpoint.rs:284` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/json_rt.rs:39` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/json_rt.rs:40` | seed | JSON round trip of a Number: NUM\|NULL (non-finite serializes as `null`), not NUM-only; the parsed number is built by perry-runtime json/parse_api.rs js_json_parse as `JSValue::number` (f64) |
| `solve/lookup.rs:173` | seed | typed-array `length` getter: typedarray/access.rs js_typed_array_length, integer `as f64` |
| `solve/own_read.rs:76` | seed | own `length` of a String primitive: string length `as f64` |
| `solve/own_read.rs:254` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `solve/range_inputs.rs:38` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/range_inputs.rs:50` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/range_inputs.rs:61` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/store.rs:466` | seed | Buffer element reads: Uint8 integer `as f64` (typedarray/access.rs) |
| `solve/store.rs:472` | seed | non-BigInt typed-array element reads: typed-array reads canonicalize NaN (typedarray/access.rs; t4/t5) |
| `solve/store.rs:473` | seed | typed-array element of an unknown kind: NUM\|BIGINT, not NUM-only |
| `solve/store.rs:476` | seed | element of a template the model does not keep: NUM\|BIGINT, not NUM-only |
| `solve/strs.rs:844` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs.rs:994` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs.rs:1313` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs.rs:1509` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs.rs:1512` | read/map | read: tests or masks the fact, seeds nothing |
| `solve/strs.rs:1581` | seed | indexOf/lastIndexOf over constant ASCII strings: string/slice_ops.rs js_string_index_of/js_string_last_index_of (i32 `as f64`) |
| `builtins/accessor_lookup.rs:110` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/methods.rs:208` | read/map | read: tests or masks the fact, seeds nothing |
| `builtins/methods.rs:258` | seed | primitive constructor called as a function: NUM\|STR\|BOOL\|BIGINT\|SYMBOL, not NUM-only |
| `builtins/methods.rs:303` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/methods.rs:422` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `builtins/object_statics.rs:436` | seed | Object.groupBy callback index: perry-runtime object/groupby.rs passes the index `as f64` |
| `builtins/realm_shapes.rs:470` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `derive/dispatch/builtin.rs:58` | read/map | read: tests or masks the fact, seeds nothing |
| `derive/dispatch/builtin.rs:138` | read/map | read: tests or masks the fact, seeds nothing |
| `derive/dispatch/builtin.rs:141` | read/map | read: tests or masks the fact, seeds nothing |
| `derive/dispatch/builtin.rs:339` | read/map | read: tests or masks the fact, seeds nothing |
| `derive/native_member.rs:46` | read/map | family/realm/const mapping: no value of its own; the seeds that use it are audited at their own rows |
| `model/key_shape.rs:584` | read/map | read: tests or masks the fact, seeds nothing |
| `shadow_writes.rs:66` | read/map | read: tests or masks the fact, seeds nothing |
| `summary/vals.rs:30` | read/map | read: tests or masks the fact, seeds nothing |
| `trunc_locals.rs:71` | read/map | read: tests or masks the fact, seeds nothing |
| `host/effects.rs:130` | seed | a provider global the host-surface manifest declares a Number data property (HOSTSURF §2.1): the provider runtime stores it as a plain double; NUM only under a loaded manifest |

## INT32-box producers claimed by code comments (CWN, P3 B1)
Two runtime comments claimed live INT32-tagged Number producers. Neither is live: no code path writes an INT32 word for
a Number, and the comments were stale (fixed in P3 B1).

| comment | code proof | running proof (qb9, main dda8f1e84 vs node 26.8.1) |
|---|---|---|
| claim at `perry-runtime/src/closure/dispatch/value_call.rs:410` "V8 supplies INT32-tagged numbers" | The V8 embedding (perry-jsruntime) was removed in #1696. `js_create_callback` is now only a stub that returns `undefined` (`closure/v8_stubs.rs:232`, and the weak Mach-O definition at :103), so nothing reaches `js_closure_v8_callback` with V8 values. The other entry, `js_closure_call_array`, is called by perry-ffi `Closure::call` (args are `JsValue`s, and `from_int32` is `n as f64`) and by ext-http (array elements). | `v8.deserialize(v8.serialize(5))`, an array `[5, -7, 0, 2147483647]` and an object `{a: 5, b: {c: 5}}`: `Object.is(x, 5)`, `x === 5`, `typeof x`, `x + 0.5` and the `Float64Array` round trip all match node. Raw bits: `v8_serde_canonical_tests.rs` asserts that a wire int32 (`'I'` + zigzag) deserializes to exactly `(n as f64).to_bits()` (`v8_serde.rs:727 int_to_value` is `v as f64`). |
| claim at `perry-runtime/src/json/stringify_scalars.rs:33` "Integer columns from the sqlite binding" | All sqlite integer readers return `JSValue::number(n as f64)`: node:sqlite `bind.rs:400 node_sqlite_integer_value`; user-function arguments `sqlite_callbacks.rs:124 integer_value_checked`; bun:sqlite and better `bind.rs:18 sqlite_value_to_jsvalue`; the ext crate `perry-ext-better-sqlite3/src/lib.rs:90` via perry-ffi `from_int32` = `n as f64`. | node:sqlite `INTEGER` rows (5, -7, 2147483647) through `.all()` and `.get()`: all checks match node. Raw bits: the `bind.rs` test `integer_columns_are_raw_double_numbers` asserts `(n as f64).to_bits()` for both `sqlite_value_to_jsvalue` and `node_sqlite_integer_value`. |
