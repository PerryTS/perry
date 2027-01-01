# Whole-program representation

How Perry chooses the machine representation of each value: `perry-wpfacts` decides it for the whole
program, and codegen obeys. Read this before you change how a number, a parameter, a field or an
array element is stored. Code comments cite the section numbers. The facts themselves are described
in [Program facts](program-facts.md).

## 1. Why

A value that is stored one way by the caller and another way by the callee is converted at every
call. Choosing a representation per function or per site only moves the conversion to the next
boundary, so the choice is made once for the whole program.

## 2. The rule

1. **wpfacts is the only representation authority.** Every value-holding node gets exactly one
   representation from the whole-program facts: bindings, temporaries, parameters, returns, call
   results, object fields and array elements. Codegen reads it and obeys it. Codegen never picks a
   representation itself: no per-site heuristics, no profitability rule, no local promotion. Codegen
   still chooses per site in these places: the `$idx$i32` index-split clones, the `spec_abi` tuples,
   and the per-function collectors (`facts_int32_locals`) for a local the facts do not cover.
2. **Representation-typed signatures are the internal ABI.** A function's parameters and return are
   passed in their representations. A boxed adapter exists only for a function that escapes to code
   the analysis cannot see.
3. **A proven Number is a canonical double.** It is never INT32-boxed, at rest or in flight, so no
   reader of a proven Number tests the INT32 tag.

Conversions exist only at **boundaries**: native/FFI calls, the dynamic constructs listed in §10,
and ⊤ nodes, meaning nodes whose facts are unknown. Inside proven code a value keeps the
representation it was given from production to last use, except for the one exact widening §3
allows: an I32 value copied or joined into an F64 node takes a `sitofp`.

A **conversion** here means re-encoding one value because two pieces of code disagree on its
representation: box, unbox, tag test, retag. An *operation* whose JavaScript semantics compute in
another domain is not a conversion. `a / b` on two I32 operands is a double division (§11), and the
`sitofp` it emits belongs to the operation, the same as `x | 0` emitting ToInt32.

## 3. Representations and how wpfacts assigns them

The scalar lattice is `I32 ⊑ F64 ⊑ Boxed` (Bool and pointers follow the same rule). `Boxed` is ⊤ and
always sound.

- **F64**: the node's values are all Numbers (the `prims` fact is exactly `{number}`).
- **I32**: F64 holds, *and* the interval fact proves every value integral and inside
  `[-2^31, 2^31)`, *and* the node carries **int demand** (below). The interval may admit `-0` only
  when no use of the value can observe the sign of a zero (a division, `**`, `Object.is`, a native
  operand and every use the facts do not classify observe it); otherwise `-0` must be impossible.
- **Boxed**: everything else, including every ⊤ node.

**Int demand** says whether an integer is worth having. It is a backward property computed by the
solver: a node has int demand when an int consumer is reachable from it along copy edges. Int
consumers are array and typed-array indices, bitwise operands, `Math.imul`, int typed-array stores,
and switch/compare chains against int constants. A counter that feeds only double arithmetic (the
`15_mandelbrot` benchmark) has no int demand, so it stays F64 and pays no conversion. A chess square
feeds indices on every path, so it is I32 everywhere it flows. Because demand is a whole-program
fact, it gives the same answer in the caller, the callee, the field and the array element. That
shared answer is what removes the churn.

Demand also flows from an integer rule's result back to its operands (`+ - * %`, unary `-`,
`++`/`--`, a loop test's clip, `Math.abs`/`min`/`max` and the integral roundings), and through
filters.

**The ring rule.** `+` and `-` on I32 operands have a result that is exact in a double (below 2^33).
When the interval fact proves that result inside i32, the node is I32 and lowers to a native
`add`/`sub` with no check. When every consumer of the result is a ToInt32 context, the operation
lowers to a wrapping i32 `add`/`sub`, which equals ToInt32 of the exact double. `*` qualifies only
when the interval proves `|a·b| < 2^53`, because `(a*b)|0` is not `Math.imul(a, b)` above that
bound. No other operation is inferred as integral (§11).

**Joins.** A copy edge from an I32 node into an F64 node is a widening (`sitofp`, exact). It happens
where the program merges an integer with a non-integer, and where an int-demanded value is copied
into a node with no int demand (one whose consumers are all double arithmetic). Both are exact and
test no tag; they are the one representation change inside proven code. A copy edge into `Boxed` is
a boundary (§6).

## 4. Representation-typed ABI

- Each function has **one signature**: the representation of each parameter node and of the return
  node. Parameter nodes already join every caller's arguments, so one signature serves every
  resolved call, and there are no clones to bound.
- A resolved call (the call graph edge is known, so the callee set is exactly known) passes and
  receives raw values. Main serves a typed signature only to a call whose callee is exactly one body
  at every copy of the call, with no spread; any other call, including one that resolves to several
  callees, takes the boxed entry. Calling several differently typed callees through the join of
  their signatures is not implemented.
- **Boxed adapters** are emitted only for escaping functions: a function whose value reaches a ⊤
  node, a native callback, a dynamic call site, a module export consumed outside the program, or a
  reflective surface. The adapter unboxes under the §12 contracts and calls the typed body.
  Non-escaping functions have no boxed entry at all. This is not implemented: every function keeps
  its boxed entry.
- Methods follow the same rule (receiver plus parameters).
- GC: raw pointer parameters keep the §13 spill-to-shadow-slot rule. Raw scalars are not roots.

## 5. Canonical doubles

- Proven code never creates an INT32-boxed Number. When an F64 or I32 value is boxed at a boundary,
  it boxes as a raw double.
- No Number is INT32-boxed. The runtime has no API that builds one, and compiled code never tests
  for the INT32 tag on a Number, proven or not.
- Heap storage is already canonical on the proven paths: number fields are raw IEEE bits (§14),
  `runtime_store_jsvalue_slot` canonicalizes INT32 stores (4b.2), and
  `canonicalize_array_numeric_store_bits` does the same for arrays.

## 6. Boundaries

Boundaries are exactly these:

- native/FFI calls, with the manifest-declared representations as the contract
- §10's soundness barriers (eval, `with`, Proxy, accessors on proof-relevant objects, reflection,
  `delete`, prototype mutation, catch joins)
- ⊤ nodes
- escaping-function adapters (§4)

Every boundary is explicit in the IR. A conversion anywhere else, other than the §3 I32-to-F64
widening, is a bug in the facts or a codegen site that is not yet following them; it is never a
tuning choice.

## 7. Fields and array elements

A field node (per class field per allocation token) and an element node (per array token) carry a
representation like any other node. Their layouts do not change:

- **F64 fields** are already raw double slots. The fact removes the remaining read-side and
  store-side checks on every receiver the facts cover, not only `Ptr<Shape>`-proven locals.
- **`number[]` elements** are already raw f64. The facts replace the local
  provenance-and-containment collector (`collectors/ptr_numarray.rs`) as the eligibility source, so
  arrays that are passed to callees qualify as well.
- **Int32Array and other int typed-array elements** are I32 at rest already.

**I32 at rest.** An I32 field is an I32 lane of its shape and an I32 element an I32 word
(`INTERNAL_WORD_TAG | (u32)v`); both are decoded and encoded only through the layout accessor
(perry-runtime `layout_slot.rs`). Proven code reads the facts, never the header bit. This layout
applies only to templates wpfacts admits (`rest_elems`, `rest_fields`): an Array no generic reader
(a builtin, a protocol, a spread, native code) can reach, and a class without heritage whose
instances no generic reader such as JSON can reach. Every other template keeps the ordinary JSValue
layout, and a lane-key site whose receiver the facts do not prove goes through `js_object_rest_get`
/ `js_object_rest_set`.

A property access whose receiver is unknown can still read or write the ordinary fields of such a
shape directly. Its cache entry for an I32 slot never allows a raw load or store: the layout
accessor decodes the slot. A shape with I32 slots always uses the indexed form of the cache, because
a bound on positions alone would expose the encoded words. An inherited read follows the same rule.

## 8. What follows the facts

| Phase | State |
|---|---|
| P0: every node has a representation and int demand, exported to codegen | done; there is no count of boundaries per module |
| P1: locals, loop variables and temporaries obey, with the ring rule for `+ - *` | done |
| P2: typed signatures (§4) | partly: a parameter the facts give I32 takes an i32 slot on entry, and a call whose every callee returns numbers is a number. The calling convention is still boxed, plus the `spec_abi` specializations |
| P3: no INT32-boxed numbers (§5) | done |
| P4: fields and elements (§7) | done for the templates wpfacts admits |
| P5: codegen makes no choice of its own | partly: the places in §2, rule 1 remain |

`PERRY_WP_REP_P1`, `PERRY_WP_REP_P2`, `PERRY_WP_REP_TEMPS`, `PERRY_FACTS_AT_REST` and
`PERRY_FACTS_INT_DEMAND` turn parts of this off, to find out which one causes a fault. No phase may
add a cache, a side table or a memo: the representation is a field of the node's facts.

## 9. Checking a change

- The program cases of `language/` and `typescript/` and the collector matrix of §13 show no new
  failure. A micro benchmark is not enough: more type knowledge reaches fast paths that it never
  runs.
- The optimized IR of the hot function has no boxing call, no INT32 tag test and no `sitofp` or
  `fptosi` other than those of an operation (§2).
- Compile time and memory on a large program stay within 5 %.

## 10. Soundness barriers

Perry has no deoptimization, so a representation must be proven; what is not proven is `Boxed`. A
TypeScript annotation proves nothing. These constructs force `Boxed`, or a checked guard, on every
value whose proof depends on them. The code and `--opt-report` call them the "§5.2 barriers":

- accessors and `Proxy` on an object whose shape the proof uses;
- `eval`, `new Function` and `with` in scope;
- a call whose target is unknown;
- native and FFI calls, whose declared representations are the contract;
- reflection on the object (`Reflect.*`, `Object.defineProperty`, `getOwnPropertyDescriptor`), and
  `delete`;
- a prototype change (`setPrototypeOf`, `__proto__`) that reaches the shape;
- a `catch` join, unless every throwing path agrees.

## 11. Operations keep their JavaScript result

- `+ - * /` on numbers are double operations. An I32 that enters one becomes a double first, which
  is exact.
- I32 operations are exact only where the language already works on integers: bitwise operators,
  `Math.imul`, integer typed-array elements and array indices. An addition may stay in I32 only
  under the ring rule of §3.
- F32 is a storage format, for `Float32Array` elements and `Math.fround`. Arithmetic widens to
  double first. No value is ever narrowed to F32 by inference.

## 12. Entering a proven context

A boxed value that enters typed code is checked. A value the row does not accept takes the boxed
path, which throws or converts as the language says. It is never converted silently.

| Target | Accepts |
|---|---|
| F64 | any number |
| I32, U32 | a number with an exact integral value in range; where the language applies ToInt32, any number through the NaN-safe `toint32_wrap`, never a raw `fptosi` |
| F32 | a number that is exact in single precision |
| Bool | `true` and `false` |
| String | a heap or short string |
| Pointer to a shape | an object with that class or shape |

NaN, the infinities, `-0`, fractions and out-of-range integers fail the I32 check.

## 13. Pointers under a moving collector

- Raw scalars are not roots.
- A raw pointer is a precise root in a registered slot, which the collector rewrites.
- A typed function stores each raw pointer parameter in such a slot on entry and reads it again
  after every safepoint: a call, an allocation, a loop back edge.
- An address derived from a pointer, such as the data of a typed array, lives only between two
  safepoints and is computed again after each one.

`scripts/gc/gc_repsel_matrix.py` runs the cases in the `representation/` and `gc/` folders of
`tests/parity/` with each representation switched off in turn, while the collector runs often and
checks the whole heap. A new representation puts its case in a `representation/` folder, gets an arm
in that script, and extends `tests/parity/language/object/representation/gc-stress.ts`, which
allocates enough to make the collector run. The matrix fails when an arm hardly ever collected, and
when an arm with a broken collector was not caught.

## 14. Fields and arrays keep their layout

Object fields are not stored unboxed beyond the I32 lanes of §7:

- a number field already holds the raw bits of its double;
- a raw string pointer would exclude short strings, which live inside the value;
- another raw kind would need a layout test in every direct reader of a slot, such as
  `JSON.stringify` and `util.inspect`, and costs more than it saves.

A store into a field of a proven shape skips `js_gc_note_slot_layout` when the value cannot be a
pointer, and `js_string_addref_if_heap_string` when it cannot be a heap string. Both conditions look
at the **value**, never at the declared type of the field: a field declared `boolean` can receive a
string through `any`. The write barrier stays, and so do both calls on a receiver that is only
guarded.

A local `number[]` is read and written without guards (`collectors/ptr_numarray.rs`) when it is
created empty or with a fixed length, never leaves the function except by `return`, and only grows.
An array created with a length can hold holes, so its unguarded reads are limited to places that
convert to a number. An indexed write to any prototype object in the module turns the optimization
off.
