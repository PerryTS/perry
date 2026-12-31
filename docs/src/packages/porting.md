# npm packages

Perry compiles the JavaScript or TypeScript of the npm packages that your program imports. The
finished program does not need `node_modules`. This page says how to choose the packages, and what
to do when one does not work.

```bash
npm install hono
```

```typescript,no-test
import { Hono } from "hono";
const app = new Hono();
app.get("/", (c) => c.text("Hello"));
const answer = await app.request("/");
console.log(await answer.text());
```

## Choosing what is compiled {#compilepackages}

| `perry.compilePackages` in package.json | What Perry compiles |
|---|---|
| missing | Every package that the program imports |
| `["hono", "@noble/*"]` | These, if they also stand in `perry.allow.compilePackages` |
| `"auto"` | Every package that the program imports, if `perry.allow.compilePackages` does not forbid it |
| `[]` or `false` | None: importing a package stops the build |

**`perry init` writes an empty list.** So in a new project, add each package that you trust to both
lists, or remove `compilePackages`:

```json
{
  "perry": {
    "compilePackages": ["hono"],
    "allow": { "compilePackages": ["hono"] }
  }
}
```

A package needs the packages it depends on in the lists too. If a package has its TypeScript source
in `src/`, Perry prefers it to the built JavaScript. [Security](../cli/security.md) has more ways to
limit packages.

## Packages that Perry replaces

A few packages contain native code. For these Perry has its own version, which it uses without a
setting:

| Package | See |
|---|---|
| `bcrypt`, `argon2` | [Cryptography](../stdlib/crypto.md) |
| `better-sqlite3` | [Databases](../stdlib/database.md) |
| `sharp` | [Other modules](../stdlib/other.md) |
| `node-pty`, `bun-pty`, `@lydell/node-pty` | |
| `@parcel/watcher` | |

The [API reference](../api/reference.md) shows which functions they have.

## Native addons

A package with `.node` files works if it uses **Node-API**. Name it exactly:

```json
{ "perry": { "nativeAddons": ["@napi-rs/snappy"] } }
```

- npm must have installed the file for the system that you build for.
- The addon is loaded by a `require`, in CommonJS or through `createRequire(import.meta.url)`. The name
  may be computed when the addon is in the package or in one of its dependencies. An `import` of a
  `.node` file does not work.
- Perry puts the addon into the directory `<program>.perry-native`. Ship it next to the program. The
  program does not need `node_modules`. A loader that lists the directories of its package with
  `fs.readdirSync`, such as `node-gyp-build`, or asks `fs.existsSync` for its addon finds what
  Perry put there.
- Perry answers for `argon2`, `bcrypt`, `better-sqlite3`, `sharp` and `@parcel/watcher` with its own
  version. To use the npm package, also list it in [`compilePackages`](../cli/package-json.md).
- Addons for V8, NAN or libuv do not work, and on phones none do. The build says so.

An addon can do everything that your program can. For a package without a working addon, look for one
in plain JavaScript, or [write a binding](../native-libraries/overview.md).

## When a package does not work

1. **The build stops.** The message names the file and the line. Most often the package loads a file
   by a computed name, or needs an addon.
2. **The program fails.** Look for the error in [What does not work](../language/limitations.md).
   Common reasons:

| The package | What to do |
|---|---|
| writes code as text (`new Function`), such as ajv | It works, slowly. Better: [`codegen`](../cli/package-json.md#codegen) |
| loads plugins from a folder | Import them in your source |
| overwrites `Array.prototype.push` or the like | Remove that polyfill |
| builds on decorators | See [Decorators](../language/decorators.md) |
| has separate files for Node.js and the browser | Choose one with [`packageAliases`](../cli/package-json.md#all-settings) or [`--module-alias`](../cli/build-values.md#replacing-a-module) |

3. **The result differs from Node.js.** That is an error in Perry.
   [Report it](https://github.com/PerryTS/perry/issues/new) with the name and version of the
   package and the smallest program that shows it.

If you must change a file in `node_modules`, keep the change with a tool such as `patch-package`, or
the next `npm install` removes it.

## With a coding agent

Perry's repository has a
[skill for this work](https://github.com/PerryTS/perry/tree/main/.claude/skills/port-npm-to-perry).
For another agent, use this text:

```text
Make the npm package <NAME> work in this project, which is compiled with Perry
(https://github.com/PerryTS/perry). Read first:
https://github.com/PerryTS/perry/blob/main/docs/src/packages/porting.md
https://github.com/PerryTS/perry/blob/main/docs/src/language/limitations.md

1. Compile a small file that imports the package, and run it. Compare its output with Node.js.
2. If it fails, find the reason in the package. Do not guess from a text search.
3. Tell me the reason and the smallest change, before you change files in node_modules.
```
