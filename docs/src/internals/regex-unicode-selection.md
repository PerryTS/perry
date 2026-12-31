# Unicode tables for RegExp

When a compiled program contains the Unicode property tables of the RegExp engine, and why the
compiler keeps them in doubt. Read this before you change
`crates/perry/src/commands/compile/collect_modules/feature_detect/regex_unicode.rs`.

The tables are large, and most programs never need them: `/[a-z]+/` does not. So they sit behind a
slot that `js_runtime_install_regex_unicode` fills before any module runs, and the compiler links
that installer only when a pattern that needs the tables **may** reach the engine.

**Missing tables never give a wrong match.** Compiling a pattern that needs them panics, and the
process ends with code 134. So every rule below prefers keeping them.

## What keeps the tables

The detector reads the HIR of the whole program, closures included. It never uses a type annotation.

**Patterns**

- A literal with the `u` or `v` flag, text outside ASCII, a property or Unicode escape, or a named
  group.
- Every RegExp built at run time, `compile`, `URLPattern`, and glob matching.
- `search`, `match` and `matchAll` with an argument that is not a primitive, a RegExp literal or a
  fresh object, and a read of these methods as a value.

**Ways to reach the constructor**

- A read of `RegExp`, `constructor`, `compile`, `Function`, `Object` or `Reflect` by name, or of a
  RegExp protocol method.
- A call or a construction through a computed name.
- A class that extends something named `RegExp`, and a global object that escapes.

**Ways to give an object the behavior of a RegExp.** `split` makes a copy from `source`, `flags` and
`constructor`, which it reads as ordinary properties. An object that inherits from a RegExp or
changes them turns an ASCII literal into a Unicode pattern.

- `Object.create`, `__proto__`, reads and writes of a prototype, definitions of properties,
  `Reflect.set`, `Reflect.apply`, `Reflect.construct`, the old `__defineGetter__` family.
- A `Proxy`, unless its target is fresh and its handler is a literal without `get`, `getPrototypeOf`
  and `getOwnPropertyDescriptor`.
- `Symbol.split`, `match`, `matchAll`, `replace` or `search` other than as a literal key of a
  member, and the same methods through `super`.

**Functions the analysis cannot follow**

- A call through a variable, parameter or call result, unless every definition of it is a fresh
  function, object or primitive, or a built-in error constructor.
- A value read through a run-time name that is stored in an object, an array, a property or a field,
  or that a getter returns: it may be called later.
- A member of a `prototype` read through a run-time name, unless it is only read from again or
  followed in a local.

**Everything that hides code:** imports of built-in modules, IPC, workers, plugins, native UI,
dynamic code, and an addon that can reach any JavaScript value (`world` in
`node_api_host_symbols.txt`). The exceptions are the built-in modules that never compile a pattern
(`module_never_compiles_patterns`).

What does not keep them: passing an ASCII literal around, `call`, `apply` or `bind` on a fresh
function, and methods of your own that are named `split`, `test` or `exec`.

## What it misses

Some values read through a run-time name are not followed, because the only safe rule would be to
keep the tables for every computed read. An example:

```js
const P = String.prototype;
[k].map(n => P[n])[0].call(subject, pattern);
```

Such a program panics as described above. So does one that hands a RegExp to an addon that replaces
its `flags`, `source` or `constructor`.

## Pages on the web

For `--target web`, `perry/ui` need not keep the tables. `optimized_libs::web_dom_is_closed` proves
this before the HIR is dropped: the program is one module, it imports only audited names of
`perry/ui`, and the code in it, callbacks included, consists of simple forms. A computed read, an
unknown call or a second module ends the proof. The browser's side only copies text and calls back
by number, so it never compiles a pattern. `tests/web-runtime/unicode.test.mjs` checks the link maps
([how to run it](../testing/web-runtime.md#browser-suite)).

## In the engine

- Compiling and validating a program resolve the slot once, when they first need the tables, and
  keep one reference to them. The search loops never look at the slot.
- The slot holds functions, never a heap value. It is set once for the process and cannot be
  replaced.
- Names of properties, case folding and sequences of characters are separate and always present.
- The proof that a program was checked (`ProgramWitness`) holds a native reference. Never build one
  from bytes. It has no padding, which the compiler asserts, because the collector scans the cell
  that holds it.
- The entry installer is part of the input of the object cache.
- `perry-perex` used from native code accepts any pattern and always installs the tables.
