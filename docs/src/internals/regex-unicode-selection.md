# Selecting RegExp Unicode membership

Perex's `selectable-unicode` feature puts nontrivial Unicode property membership
behind an install-once provider slot. `js_runtime_install_regex_unicode` fills
that slot before module initialization. The default/full runtime installer also
fills it. The engine installer does not retain this database on its own.

The compiler retains the installer where a pattern that may need membership
can reach the compiler:

- a literal in Unicode or sets mode, or with non-ASCII text, property escapes,
  Unicode escapes or named-group syntax, wherever the literal appears;
- every dynamic RegExp construction, `compile`, URLPattern and glob matching;
- `search`, `match` and `matchAll` with an argument that is not an immediate
  primitive, RegExp literal or fresh closed object, and any read of those
  methods as a value;
- a named read of `RegExp`, `constructor`, `compile`, `Function`, `Object` or
  `Reflect` (the last two because an alias bypasses the dedicated reflective
  lowerings), a literal key naming one of them, a read of a RegExp protocol
  method (`Symbol.split`, `matchAll`, `match`, `replace`, `search`), and a call
  or construction through a computed member key;
- every way to give an object a RegExp's protocol surface: a Proxy whose
  target is not a fresh function, object or array, or whose handler is not an
  object literal free of `get`, `getPrototypeOf` and
  `getOwnPropertyDescriptor` traps; `__proto__` in a literal, an assignment or
  an `Object.assign` source; `Object.create`; prototype reads and writes,
  including `F.prototype = value` and a write through a run-time key whose
  value is not a fresh primitive, function, object or array; the legacy
  `__lookupGetter__`, `__lookupSetter__`, `__defineGetter__` and
  `__defineSetter__`; property (re)definition, `Reflect.set`, `Reflect.apply`
  and `Reflect.construct`. The definition of a literal `__esModule` key, which
  every transpiled CommonJS module holds, is no producer;
- any `Symbol.split`, `Symbol.match`, `Symbol.matchAll`, `Symbol.replace` or
  `Symbol.search` value other than a literal key of a member definition or
  assignment, and a `super` read or call of `match`, `search`, `matchAll`,
  `split`, `replace`, `compile` or `constructor`;
- a class whose parent is named `RegExp`, and an escaped global object.

The protocol methods read `source`, `flags` and `constructor` through ordinary
property access, so an object that inherits from a RegExp or redefines those
members turns split's species copy of an ASCII literal into a Unicode pattern.
Without one of those forms, retaining or passing an ASCII literal cannot: the
species copy keeps its source and flags. Function values, `call`, `apply`
and `bind` on a fresh function, user methods named `split`, `test` or
`exec`, and a Proxy over a fresh target with a closed handler therefore do
not retain the tables. The detector
enters closure bodies, which the generic expression walker does not.

A call, construction, `call`, `apply` or `bind` through a binding,
parameter or call result also retains the tables, unless every definition of
that local is a fresh function, object, primitive, closed Proxy or a global
error constructor (`const E = TypeError`). A sequence callee
(`(0, ns.f)(x)`) counts by its last operand. So does a
run-time-key read, or a local holding one, stored in an object or array
literal, a property write or a class field initializer, or returned by a
getter: the value may be a
producer called later (`const f = value[key]; f.call(receiver, pattern)`,
`{ m: value[key] }.m(pattern)`). An instance counts as fresh only when its
whole parent chain is declared classes ending at a root and no constructor on
it returns a value.

A run-time-key read of a `prototype` member (`C.prototype[key]`,
`C['prototype'][key]`, `Reflect.get(C.prototype, key)`), or a local holding
one, retains the tables wherever its value goes other than a member read or a
followed local binding, and whenever a function returns it: a built-in handed
it as a callback (`['a'].map(String.prototype[key], 'xa')`) calls it with a
receiver that no call site names (#16420).

Other values derived from a run-time-key read stay untracked, because no
static rule short of treating every computed read as a producer covers them:
a value that reaches a callee through a return value, a field or a container
other than an object or array literal, where the callee is a property, an
indexed element or `call` on one. Examples are
`const P = String.prototype; [k].map(n => P[n])[0].call(subject, pattern)` and
`const P = String.prototype; ['a'].map(P[k], subject)`. The same holds for a protocol method read
through a run-time key and stored where the runtime's own `split` or
`matchAll` later invokes it. None of these returns a wrong match: compiling a
pattern that needs membership without the installer panics in Perex, and the
process aborts with exit status 134, as described below.

Native modules other than the built-ins that never compile a pattern (no glob
matching, RegExp (de)serialization or source evaluation: `assert`, `buffer`,
`crypto`, `events`, `http`, `net`, `os`, `stream`, `util`, `zlib` and the others
named by `module_never_compiles_patterns`), IPC, workers, addons, plugins, native UI and
deferred dynamic code are open producers and retain the database
conservatively. These are whole-program
unions collected before code generation; the entry installer is part of the
object cache input. The selection uses actual HIR construction and
`Class::is_literal_shape`, not TypeScript annotations, and does not infer
run-time strings from annotations or mutable bindings. ASCII group validation
returns before membership; ordinary character ranges, whitespace classes and
case-fold tables do not access the property database.

For `--target web` only, the DOM adapter can be a closed UI producer.
The driver remembers the explicit target before rewriting it to Preview 1.
Before handing HIR to the object jobs, it checks that the entry is the entire
program, with only static named imports of audited `perry/ui` operations.
`optimized_libs::web_dom_is_closed` accepts primitive values, local reads,
arrays, addition, literal shapes, UI operations and directly inspected
closures. It enters reactive text's immediately invoked closure and its
listener. A computed read, arbitrary call, additional module, missing body,
unrecognized operation or exhausted traversal budget fails the proof.

The host copies text and manipulates DOM handles; a button carries an opaque
callback ID. State updates and callback invocation stay in the guest, where
the proof covers their bodies. Neither side compiles a pattern on behalf of
these operations. The linker import list alone cannot establish that fact:
it says nothing about code a callback can run.

The proof bit defaults to false. The WASI link regenerates its installer
from the context after the HIR is gone, including on object-cache hits.
Only the UI reason for Unicode membership is discharged; other producers
and other uses of `needs_ui` (including JSON) are unchanged. Plain Preview 1
does not opt in. `tests/web-runtime/unicode.test.mjs`
checks link maps and runs the controls in Chromium and WebKit
([how to run it](../testing/web-runtime.md#browser-suite)).

Membership callers in Perex include both executors, atom filtering, candidate
construction, named-group parsing and binary-program validation. Compilation and
validation resolve the slot once, when they first need membership. The validated
Program view and binding witness retain one reference to an immutable provider table. Evaluator and atom queries
project its membership function once into their execution state. The single DFA
implementation is generic over its zero-sized provider, so membership calls
inline into character-class construction. Its cached entry selects the entire
instantiation before the search loops. Neither executor reads or checks the slot.
Property-free programs never resolve it. Property descriptors/name lookup, case-fold data and properties
of strings have separate references and remain available. A missing installation
panics during compilation/validation instead of returning an incorrect match;
the compiler must therefore retain installation for every open producer.
Native `perry-perex` clients accept arbitrary patterns and install unconditionally.

The slot holds only immutable native functions, never a GC value. Its selected
DFA entry table is retained by a native pointer in the program capability. Installation is
process-wide, idempotent, thread-safe and cannot be replaced after installation.
The VM projects only the word view and membership query into its execution
state; the generic DFA projects only the word view. The linker order lists the
specialized DFA symbols beside their shared predecessors so selection preserves
the hot code layout. Its read-only jump-table and dispatch-table keys likewise
stay beside the existing regex data entries, so monomorphization preserves data
placement as well as code placement.

Perex program words remain relocatable property IDs. The process-local witness
carries native code, not a GC-managed address, and witnessed relocation reuses
it without slot access. Perry stores witnesses as typed MaybeUninit values
behind a presence tag. Perex exposes an explicit padding check; compile-time
assertions guarantee every byte in a recorded witness is initialized for heap
scanning. Arbitrary integer images must never be read as witnesses because a
native provider reference has validity and provenance requirements.
