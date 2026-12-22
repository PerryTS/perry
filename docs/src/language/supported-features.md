# Supported TypeScript Features

Perry compiles a practical subset of TypeScript to native code. This page lists what's supported.

## Primitive Types

```typescript
{{#include ../../examples/language/supported_features.ts:primitives}}
```

All primitives are represented as 64-bit NaN-boxed values at runtime.

## Variables and Constants

```typescript
{{#include ../../examples/language/supported_features.ts:variables}}
```

Perry infers types from initializers — `let x = 5` is inferred as `number` without an explicit annotation.

## Functions

```typescript
{{#include ../../examples/language/supported_features.ts:functions}}
```

## Classes

```typescript
{{#include ../../examples/language/supported_features.ts:classes}}
```

Supported class features:
- Constructors
- Instance and static methods
- Instance and static properties
- Inheritance (`extends`)
- Method overriding
- `instanceof` checks (via class ID chain)
- Singleton patterns (static method return type inference)

## Enums

```typescript
{{#include ../../examples/language/supported_features.ts:enums}}
```

Enums are compiled to constants and work across modules.

## Interfaces and Type Aliases

```typescript
{{#include ../../examples/language/supported_features.ts:interfaces}}
```

Interfaces and type aliases are erased at compile time (like `tsc`). They exist only for documentation and editor tooling.

## Arrays

```typescript
{{#include ../../examples/language/supported_features.ts:arrays}}
```

Generic `Array.prototype` methods box Symbol receivers with `ToObject`.
Without an inherited `length`, the wrapper has array-like length zero;
mutators such as `reverse` and `sort` return that Symbol wrapper.

## Objects

```typescript
{{#include ../../examples/language/supported_features.ts:objects}}
```

## Destructuring

```typescript
{{#include ../../examples/language/supported_features.ts:destructuring}}
```

## Template Literals

```typescript
{{#include ../../examples/language/supported_features.ts:template-literals}}
```

## Spread and Rest

```typescript
{{#include ../../examples/language/supported_features.ts:spread-rest}}
```

## Closures

```typescript
{{#include ../../examples/language/supported_features.ts:closures}}
```

Perry performs closure conversion — captured variables are stored in heap-allocated closure objects.

## Async/Await

```typescript
{{#include ../../examples/language/supported_features.ts:async-await}}
```

Perry compiles async functions to a state machine driven by its own event loop (turnloop).

## Promises

```typescript
{{#include ../../examples/language/supported_features.ts:promises}}
```

## Generators

```typescript
{{#include ../../examples/language/supported_features.ts:generators}}
```

## Map and Set

Both `Map` and `WeakMap` support `getOrInsert(key, value)` and
`getOrInsertComputed(key, callback)`. An existing entry wins even when its
value is `undefined`. For a missing key, the computed form calls
`callback(key)`, stores its return value and returns it. This store replaces
any value the callback inserted for the same key.

The Set methods `union`, `intersection`, `difference`, `symmetricDifference`,
`isSubsetOf`, `isSupersetOf` and `isDisjointFrom` accept a set-like object
with a numeric size and callable `has` and `keys` properties. A Map qualifies
because its `keys()` iterator yields the keys used by `has()`. The four
methods that return a Set use the method's own realm.

```typescript
{{#include ../../examples/language/supported_features.ts:map-set}}
```

## Regular Expressions

```typescript
{{#include ../../examples/language/supported_features.ts:regex}}
```

## Error Handling

```typescript
{{#include ../../examples/language/supported_features.ts:errors}}
```

## JSON

```typescript
{{#include ../../examples/language/supported_features.ts:json}}
```

## typeof and instanceof

```typescript
{{#include ../../examples/language/supported_features.ts:typeof-instanceof}}
```

`typeof` checks NaN-boxing tags at runtime. `instanceof` walks the class ID chain.

## Modules

ES module syntax is fully supported: named exports, default exports, and
re-exports.

The exporting module:

```typescript
{{#include ../../examples/language/modules/utils.ts:exports}}
```

The importing module:

```typescript
{{#include ../../examples/language/modules/main.ts:imports}}
```

Top-level `this` follows the module goal. In an ES module it is `undefined`,
per ECMA-262 §16.2.1.6.4; Perry treats a file as an ES module when its extension
or nearest `package.json` says so (`.mjs`, `.mts`, `"type": "module"`) or when
the source itself has an `import`/`export` declaration. A CommonJS file keeps
the CommonJS meaning: top-level `this` is the `module.exports` stand-in object
(not `globalThis`).

## BigInt

```typescript
{{#include ../../examples/language/supported_features.ts:bigint}}
```

## String Methods

```typescript
{{#include ../../examples/language/supported_features.ts:string-methods}}
```

## Math

```typescript
{{#include ../../examples/language/supported_features.ts:math}}
```

## Date

```typescript
{{#include ../../examples/language/supported_features.ts:date}}
```

## Console

```typescript
{{#include ../../examples/language/supported_features.ts:console}}
```

As in Node, the `console` methods write through `process.stdout.write` or `process.stderr.write` when a program replaces it, on the stream or on its prototype (`process.stdout` and `process.stderr` do not own `write`; they inherit it): one `write(line, errorHandler)` call per line, with `this` set to the stream. An exception thrown by the replacement is swallowed, except a stack overflow.

## Garbage Collection

Perry uses a tracing generational collector with automatic allocation-pressure and safepoint scheduling. You can also request collection explicitly:

```typescript
{{#include ../../examples/language/supported_features.ts:gc}}
```

Copying minors, non-moving fallbacks and full sweeps cooperate with precise generated roots and runtime root scanners. Conservative stack scanning is diagnostic-only. See the [memory model](../internals/memory-model.md) for allocation and rooting details.

## JSX/TSX

Perry's parser and HIR understand JSX syntax (parsed via SWC, lowered in
`crates/perry-hir/src/jsx.rs`) and `.tsx` files link through Perry's built-in
`jsx()` / `jsxs()` runtime path. You do not need a local
`react/jsx-runtime` package just to compile TSX.

```tsx
import { Box, Text } from "perry/tui";

function Greeting({ name }: { name: string }) {
  return <Text>{`Hello, ${name}!`}</Text>;
}

const page = <div className="card"><Greeting name="Perry" /></div>;
const app = <Box><Greeting name="TUI" /></Box>;
```

JSX elements are transformed to function calls via the `jsx()` / `jsxs()`
runtime. Perry's built-in adapter supports HTML-style intrinsic tags,
fragments, function components, and compile-time rewrites for `perry/tui`
`Box` / `Text` so those TUI JSX forms lower to the same native builders as the
function-call form.

Caveat: this is Perry's TSX runtime, not React DOM or full React reconciler
semantics. For `perry/ui`, or for `perry/tui` intrinsics whose JSX rewrite has
not landed yet, the function-call form remains the canonical native API.

## JavaScript (`.js`) Input

Perry is a TypeScript compiler, but TypeScript is a superset of JavaScript — so
Perry also compiles plain JavaScript. `.js`, `.cjs`, `.mjs`, and `.jsx` files are
parsed as JavaScript (decorators, JSX, and import attributes enabled) and lowered
through the exact same native pipeline as `.ts`. No type annotations are required.

```bash
perry compile src/main.js -o myapp
./myapp
```

Dynamic evaluation and CommonJS have supported paths, with limits on interpreter behavior and runtime module loading. See [Limitations](limitations.md) for the current boundaries.

## Build-time macro imports

An import with `with { type: "macro" }` calls its exported functions during
compilation and replaces each call with its JSON result:

```typescript,no-test
import { readTemplates } from "./templates.macro.ts" with { type: "macro" };
const templates = await readTemplates();
```

Perry compiles a temporary native runner using its own compiler and host
runtime; Node and Bun are not required. The runner awaits Promise results.
Calls in one importing module share the macro module instance and execute in
syntax traversal order, with nested calls evaluated before their consumers. Each result is captured
before later calls can mutate the macro module's objects; static arguments
receive JSON values rather than references into an earlier result.
Macro calls run on every compilation, so changes to build-time input files are
observed even when ordinary compilation caching is enabled. The macro import
and its initializer do not enter the application's runtime
module graph.

Arguments must be statically known. JSON literals, arrays, objects, constant
bindings, arithmetic, conditionals, templates and earlier macro results have
supported paths. Object-valued constants must be used only in static macro
arguments; aliases or other uses are conservatively refused. Dynamic calls,
spread arguments, and escaping macro function bindings are compile errors
naming the import. Type annotations do not establish static values.

Results support null, booleans, Unicode scalar strings, finite numbers other
than negative zero, dense arrays and
plain objects. Object property order and own data keys are preserved. Functions,
undefined, symbols, BigInt, cycles, accessors, non-enumerable properties and
unsupported object instances fail compilation. Bun extensions such as Blob
and Response serialization are not supported. A thrown error, rejected Promise
or recursive macro expansion also fails compilation with the import identified.

Macro file reads access the build machine's files. A macro's `import.meta.url`
identifies its real source file while the native runner executes, including
when the application uses `--source-root`. Inline the contents that the installed
application needs; an ordinary runtime file read is not packaged by this feature.
Runtime `import.meta` lowering is unchanged.

## Node.js Compatibility

Perry implements a large, real (non-stub) slice of the Node.js standard library —
`fs`, `http`/`https`/`http2`, `net`/`tls`, `dns`/`dgram`, `crypto`, `stream`
(+ `stream/web`), `events`, `child_process`, `cluster`, `worker_threads`, `zlib`,
`process`, `async_hooks` / `AsyncLocalStorage`, `Atomics` / `SharedArrayBuffer`,
and the WHATWG web globals (`fetch`, `URL`, streams, `structuredClone`,
WebCrypto, …). Against Node's own test suite (node v26, 53 `node:*` modules)
Perry passes ~97% of cases, with overall Node/TypeScript compatibility around
95%. The per-module surface and remaining gaps are tracked in
`docs/runtime-parity-gaps.md`.

## Next Steps

- [Type System](type-system.md) — Type inference and checking
- [Limitations](limitations.md) — What's not supported yet
