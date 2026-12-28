# What works

This page shows the TypeScript and JavaScript that Perry compiles. Start here if you want to
know whether your code will build; [What does not work](limitations.md) has the exceptions.

You can write TypeScript (`.ts`, `.tsx`, `.mts`, `.cts`) or JavaScript (`.js`, `.jsx`, `.mjs`,
`.cjs`), and mix both. Everything on this page works in JavaScript too, without the types.

| Subject | What works |
|---|---|
| Values | numbers, strings, booleans, `bigint`, `symbol`, `null`, `undefined` |
| Functions | default and rest parameters, closures, generators, `async`, `for await` |
| Classes | inheritance, getters, static and `#private` members, static blocks, extending built-ins such as `Error`, `Array` or `Map` |
| Objects | destructuring, spread, computed keys, `?.`, `??`, `Object.defineProperty`, `Proxy`, `Reflect` |
| Collections | `Array`, typed arrays, `Map`, `Set`, `WeakMap`, `WeakSet`, `WeakRef`, `FinalizationRegistry` |
| Text | template strings, tagged templates, regular expressions with lookbehind and named groups |
| Data | `JSON`, `Date`, `Temporal`, `Intl` |
| Modules | `import`, `export`, `import type`, top-level `await`, `require`, `import()` of a fixed name |
| Errors | `try`, `catch`, `finally`, `Error.cause`, `using` |
| TypeScript | enums, interfaces, generics, namespaces, parameter properties, [some decorators](decorators.md) |

## Types

Types help you and your editor. Perry removes them and does not check them:

```typescript
{{#include ../../examples/language/supported_features.ts:interfaces}}
```

### Checking types {#type-checking}

Install this version of TypeScript, which is the only one that Perry works with, and add
`--type-check`:

```bash
npm install --save-dev typescript@7.1.2
perry compile main.ts -o app --type-check
```

The project needs a `tsconfig.json`. Type errors then stop the build. If TypeScript is missing
or has another version, Perry prints a warning and compiles without checking, so run `tsc` in
CI as well.

A wrong type does not break a program: Perry looks at the values too. A cast with `as` changes
nothing at run time, as in Node.js.

## Functions and classes

```typescript
{{#include ../../examples/language/supported_features.ts:functions}}
```

```typescript
{{#include ../../examples/language/supported_features.ts:classes}}
```

```typescript
{{#include ../../examples/language/supported_features.ts:closures}}
```

## Enums

```typescript
{{#include ../../examples/language/supported_features.ts:enums}}
```

## Arrays, objects and collections

```typescript
{{#include ../../examples/language/supported_features.ts:arrays}}
```

```typescript
{{#include ../../examples/language/supported_features.ts:objects}}
```

```typescript
{{#include ../../examples/language/supported_features.ts:destructuring}}
```

```typescript
{{#include ../../examples/language/supported_features.ts:spread-rest}}
```

```typescript
{{#include ../../examples/language/supported_features.ts:map-set}}
```

`Map` and `WeakMap` also have `getOrInsert` and `getOrInsertComputed`, and `Set` has `union`,
`intersection`, `difference` and the other set methods.

Iterators have `map`, `filter`, `take`, `drop`, `flatMap`, `reduce`, `toArray`, `some`, `find`
and the rest, and also `join(separator)` and `includes(value)`.

## Asynchronous code

```typescript
{{#include ../../examples/language/supported_features.ts:async-await}}
```

```typescript
{{#include ../../examples/language/supported_features.ts:promises}}
```

```typescript
{{#include ../../examples/language/supported_features.ts:generators}}
```

## Text and regular expressions

```typescript
{{#include ../../examples/language/supported_features.ts:template-literals}}
```

```typescript
{{#include ../../examples/language/supported_features.ts:string-methods}}
```

```typescript
{{#include ../../examples/language/supported_features.ts:regex}}
```

## Errors

```typescript
{{#include ../../examples/language/supported_features.ts:errors}}
```

## Modules

The module that exports:

```typescript
{{#include ../../examples/language/modules/utils.ts:exports}}
```

The module that imports:

```typescript
{{#include ../../examples/language/modules/main.ts:imports}}
```

A file is an ES module if it has `import` or `export`, or if its ending or the nearest
`package.json` says so. `this` outside a function is then `undefined`, and in a CommonJS file
`module.exports`.

## JSX

`.tsx` and `.jsx` files work without a package. Perry has its own `jsx()` function with HTML
tags, fragments and function components:

```tsx
import { Box, Text } from "perry/tui";

function Greeting({ name }: { name: string }) {
  return <Text>{`Hello, ${name}!`}</Text>;
}

const app = <Box><Greeting name="Perry" /></Box>;
```

This is not React: there are no hooks of React and no DOM. For [`perry/ui`](../ui/overview.md)
write function calls instead of JSX. Solid is supported, see
[`jsx`](../cli/package-json.md#jsx).

## Code that runs while compiling

An import with `type: "macro"` calls the function during the compile and puts the result in
its place:

```typescript,no-test
import { readTemplates } from "./templates.macro.ts" with { type: "macro" };
const templates = await readTemplates();
```

- The arguments must be known while compiling: constants, or results of other macros.
- The result must be `null`, a boolean, a string, a finite number, or an array or object of
  these. Anything else, or an error in the macro, stops the build.
- Macros run at every compile, also when nothing changed.
- A macro reads the files of the computer that compiles. Return their content; the files are
  not put into the program.

## Garbage collection

Memory is freed by itself. To start a collection yourself:

```typescript
{{#include ../../examples/language/supported_features.ts:gc}}
```

[Explicit memory control](../internals/explicit-memory.md) has more.
