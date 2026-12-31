# What does not work

This page lists where a Perry program differs from the same program in Node.js, and what you
can do about it. Read it before you bring a large program to Perry. For modules such as `fs`,
see [Node.js modules](../stdlib/node-modules.md).

| Subject | In short |
|---|---|
| [Types](#types-are-not-checked) | Not checked, unless you ask |
| [Code loaded while running](#dynamic-code-and-module-loading) | Only files that were there when you compiled |
| [`eval` and `new Function`](#eval) | Work, slowly, in an interpreter; can be refused |
| [Built-in objects](#built-in-objects-are-read-only) | The methods of built-in prototypes cannot be replaced |
| [Mocks](#replacing-built-in-functions) | `spyOn` cannot replace some global functions |
| [Decorators](decorators.md) | Cannot replace a class or a method |
| [WebAssembly](#webassembly) | Works for simple modules, with a library that Perry downloads |
| [Error stacks](#error-stacks) | File names without line numbers |
| [npm packages](../packages/porting.md) | No V8 or NAN addons |
| [Threads](#threads) | Values are copied between threads |

## Types are not checked

A parameter with the type `string` accepts a number at run time, as in Node.js. Perry does not
report type errors either:

```typescript
{{#include ../../examples/language/limitations.ts:erased-types}}
```

Use [`--type-check`](supported-features.md#type-checking) while compiling, and `typeof` or
`instanceof` for data that comes from outside:

```typescript
{{#include ../../examples/language/limitations.ts:type-narrowing}}
```

## Code loaded while running {#dynamic-code-and-module-loading}

`import()` and `require()` find Perry's own modules and the files that were compiled into the
program. **A file or package that is installed later cannot be loaded**, so a plugin system that
reads JavaScript from a folder does not work. Import the plugins in the source and compile again,
or write them as [native plugins](../plugins/overview.md).

- `import("./page.js")` with a fixed name compiles the file into the program.
- `import(name)` with a name known only at run time looks for a compiled file with that name, and
  otherwise fails with `ERR_MODULE_NOT_FOUND`. `--strict-dynamic-import` refuses it while
  compiling.
- `new Worker(new URL("./worker.js", import.meta.url))` compiles the file of the worker. A
  computed name fails with an error.

**A script beside the source.** `import(new URL("./file.js", base))`, also with `.href` or `String(...)`, can have a base that is known only at run time, such as `pathToFileURL(process.argv[1])`. When a script stands at that relative path from the importing module, Perry compiles it into the executable and prints an `Import by URL:` line. The program loads it when the address computed at run time is the `file:` URL of the script where it stood at compile time. `process.argv[1]` and `import.meta.url` give the place of the source, so it does not matter where the executable stands. A base of `process.execPath` is the place of the executable: it names the script only when both are in the same folder. Any other address, and one with a query or a fragment, rejects with `ERR_MODULE_NOT_FOUND`. A script whose static imports cannot be linked, for example because a package is not installed, is left out with a warning, and its import rejects. The address must be written in the `import()` itself: a URL held in a variable is not followed.

**Data files** can be loaded at any time, with an absolute path or a `file://` address:

```typescript,no-test
import { pathToFileURL } from "node:url";
const { default: config } = await import(pathToFileURL(configPath).href, {
  with: { type: "toml" },
});
```

The type is `"json"`, `"toml"`, `"text"` (a string) or `"file"` (the path).

## eval and new Function {#eval}

A constant text is compiled with the program. A text known only at run time is run by a small
interpreter. That is slower, and the program becomes larger, because it must contain everything
such a text could use. [`dynamicCode`](../cli/package-json.md#dynamiccode) leaves parts out.
Many libraries can write their code before you compile instead, see
[`codegen`](../cli/package-json.md#codegen).

The interpreter does not run `async` functions, generators, tagged templates and `BigInt`
literals: it throws a `TypeError` that names what it found. An assignment to a `const`
changes its value instead of throwing.

### Refusing code run from text {#refusing-eval}

`"perry": { "eval": "error" }` in `package.json`, or `eval = "error"` under `[perry]` in `perry.toml`, makes the build fail when a check finds that the program or one of its packages hands `eval`, `Function()` or `new Function()` a text that is known only at run time. `strict = true` does the same, and also turns on `--strict-dynamic-import` and `--strict-unimplemented`. The build prints one line per place, with file and line. `eval = "defer"` is the default, and `PERRY_ALLOW_EVAL=1` turns the refusal off for one build. A constant text that Perry compiles is not refused; one that it would have to leave to the interpreter is.

The compiler follows the function through other names (`const F = Function`), `(0, eval)`, `globalThis.eval`, `call`, `apply` and `bind`, `Reflect.apply` and `Reflect.construct`, a class that extends `Function`, and the `constructor` of a function that the module declares.

This check helps you to notice such code. It does not see every call and it is no barrier; use the operating system for that. `node:vm`, and `eval` or `Function` passed on as a value, are not refused.

`setTimeout(text)` throws a `TypeError` as in Node. A `data:` import or an eval `Worker` whose text is built at run time fails when it is reached; `--strict-dynamic-import` refuses that `import()` at compile time.

### What such code cannot change {#code-run-from-text}

Code from a text cannot change or extend a built-in object such as `Map.prototype`, `Math` or
`Array`; it throws a `TypeError`:

```typescript,no-test
new Function(text)();          // text: "Map.prototype.foo = 1"
                               // TypeError: Cannot add member Map.prototype.foo: interpreted
                               // code (eval, new Function, vm) does not change built-in objects
                               // in a compiled program
```

The same holds for the `constructor` of a built-in prototype, which such code cannot replace,
redefine or delete, and for `Object.setPrototypeOf` on a built-in object. Reading and calling
`constructor` works, and so does setting it on the text's own prototypes.

It can add to the global object, to the exports of a module, to its own classes and to objects of
the program. Put a polyfill in a source file instead.

## Built-in objects are read-only

The methods of built-in prototypes (`Object.prototype`, `Array.prototype`, `String.prototype`,
`Map.prototype`, `Date.prototype` and so on) cannot be replaced, deleted or redefined. Perry
compiles calls such as `list.push(x)` without looking the method up.

```typescript,no-test
(Array.prototype as any).myHelper = function () { /* … */ };  // works: a new name
Math.random = () => 0.5;                                      // works: not a prototype
(Array.prototype as any).push = () => 0;                      // TypeError: Cannot replace …
(Object.prototype as any).extra = 1;                          // TypeError: Cannot add …
```

- Nothing can be added to `Object.prototype`, `Function.prototype`, `Iterator.prototype` and the
  prototype of array iterators. `Array.prototype` accepts no number as a name.
- No `return` can be added to the iterators of `Map`, `Set` and strings, and no `__proto__` to
  any of these prototypes.
- Functions such as `Math.random`, `Date.now` and `JSON.stringify`, `console`, `process`, `fetch`,
  and the prototypes of `URL`, typed arrays and the classes of Node.js can be replaced.
- `Object.setPrototypeOf` works on your own objects and classes.

A polyfill that first checks whether a method exists works. Remove one that always overwrites.

### Replacing built-in functions (mocks) {#replacing-built-in-functions}

A built-in function replaced by its name in the source is called, as in Node.
A generic helper such as `spyOn(obj, key)` or `stub(obj, key)` stores under a
key that only exists at run time, and that store throws a `TypeError` when it
would replace a built-in that the program calls directly:

```typescript,no-test
Buffer.from = fake;            // works: the source names the member
spyOn(Math, "random");         // works
spyOn(Buffer, "from");         // TypeError: Cannot replace built-in member from … through a
                               // computed or copied key (when the program calls Buffer.from)
```

- **Work through a helper:** members of `Math`, `Date`, `JSON`, `Object`,
  `Number`, `String`, `Symbol`, `Array`, `Reflect`, `Promise`, `BigInt` and
  `Error`, `console.*`, `fetch`, and members of the program's own objects and classes.
- **Throw through a helper:** global functions such as `setTimeout` and
  `parseInt`, statics such as `Buffer.from`, `URL.canParse` and
  `Response.json`, and `crypto.randomUUID`.
- **Ignored without an error:** `process.*` (a mocked `process.exit` still
  exits), and `new Date()` after `globalThis[key] = FakeDate`.

Write the name in the source, or compile with
[`--allow-computed-builtin-writes`](../cli/flags.md#checks-and-security), to make the
stores that throw work.

## Sort order of a few languages {#collation}

`localeCompare` and `Intl.Collator` have no rules of their own for Hawaiian, Greenlandic, Lakota,
Northern Sami, Inari Sami and Yiddish, and none for the `-u-va-posix` variant of English. They
sort these as English, although `resolvedOptions().locale` names the language.

## WebAssembly

A program whose source names `WebAssembly` uses an interpreter for it, from a library that Perry
downloads once (`perry target add --wasm-host`). It runs modules whose functions take and return
numbers and `externref` values. Imported tables, memories and globals, `funcref` parameters and
results, and `compileStreaming` and `instantiateStreaming` do not work.

If the program reaches `WebAssembly` only through a variable, as minified code does, there is no
interpreter: `compile` and `instantiate` fail with a `CompileError` and `validate` returns
`false`, so packages with a fallback use it. `--enable-wasm-runtime` includes the interpreter.

## Error stacks

`error.stack` names the files, but no lines or columns. Functions that the compiler merged into
their caller are missing. `Error.captureStackTrace` ignores its second argument. For lines, use a
[debugger](../cli/debugging.md).

## Threads

`perry/thread` copies values between threads, and a function that runs on another thread cannot
use variables that change. Only a `SharedArrayBuffer` is shared; create its typed arrays inside
each thread. See [Threads](../threading/overview.md).

## Proxy and weak references

`Proxy` and `Reflect` work with the usual traps, but not every built-in function calls every trap
that Node.js calls. `WeakRef` and `FinalizationRegistry` work; when an object is collected is not
fixed, as in any engine.
