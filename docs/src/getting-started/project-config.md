# Project Configuration

Perry projects use `perry.toml` and `package.json` for configuration. No special config file is required for basic usage, but larger projects benefit from Perry-specific settings.

Build-time identifier substitutions can also be configured in `perry.json`'s
`define` map. See [build-time values](../cli/build-values.md) for
the syntax and the command-line flag.

> **Looking for the full perry.toml reference?** See [perry.toml Reference](../cli/perry-toml.md) for every field, section, platform option, and environment variable.

## Basic Setup

```bash
perry init my-project
cd my-project
```

This scaffolds `perry.toml`, `package.json`, a starter `src/main.ts`, `.gitignore`, and `tsconfig.json` (plus Perry type stubs under `.perry/types/`).

## package.json

The generated `package.json` carries the npm-interop layer. The `perry.compilePackages` array is seeded empty — it is the sole config home for that setting (it is read only from `package.json`, never from `perry.toml`):

```json
{
  "name": "my-project",
  "version": "0.1.0",
  "private": true,
  "main": "src/main.ts",
  "perry": {
    "compilePackages": []
  }
}
```

### Perry Configuration

The `perry` field in `package.json` controls compiler behavior:

#### `jsx`

Perry compiles Solid universal JSX ahead of time when the source file's nearest
`tsconfig.json` sets `compilerOptions.jsxImportSource` to `@opentui/solid` or
`perry-solid`. JSONC comments and inherited settings through `extends` are
supported. Each package can have its own JSX configuration.

To explicitly select another Solid universal renderer, set its module name:

```json
{ "perry": { "jsx": { "runtime": "@opentui/solid" } } }
```

The existing `"jsx": "solid"` selects `perry-solid`; `"jsx": "default"`
disables automatic Solid detection. A host setting overrides per-file
detection. The equivalent TOML setting is `[perry]` with
`jsx = { runtime = "@opentui/solid" }`; TOML overrides the host's package setting.
React/Preact import sources keep their existing JSX behavior.

In a Solid universal graph, `solid-js` and `solid-js/store` use their reactive
client builds, including imports from dependencies. With `--platform bun`,
`@opentui/solid` selects `index.bun.js`; otherwise it selects `index.js`.
JSX compilation itself does not require Babel or a runtime loader plugin.

#### `compilePackages`

List npm packages to compile natively instead of routing through the JavaScript runtime:

```json
{
  "perry": {
    "compilePackages": ["@noble/curves", "@noble/hashes"]
  }
}
```

> **Two-key opt-in.** Listing a package is not sufficient on its own. Compiling
> third-party TypeScript into your binary is a privileged operation, so every
> entry in `compilePackages` must *also* be matched by an entry in
> `perry.allow.compilePackages` in the same `package.json` — otherwise the build
> refuses. Patterns accept exact names, scope wildcards (`"@scope/*"`), or the
> universal `"*"`:
>
> ```json
> {
>   "perry": {
>     "compilePackages": ["@noble/curves", "@noble/hashes"],
>     "allow": { "compilePackages": ["@noble/*"] }
>   }
> }
> ```
>
> For one-off builds where editing `package.json` isn't an option, set
> `PERRY_ALLOW_PERRY_FEATURES=1` to opt every name in (and `=0` to force the
> refusal even when `package.json` opted in).

When a package is listed here, Perry:
1. Resolves the package in `node_modules/`
2. Prefers TypeScript source (`src/index.ts`) over compiled JavaScript (`lib/index.js`)
3. Compiles all functions natively through LLVM
4. Deduplicates across nested `node_modules/` to prevent duplicate linker symbols

This is useful for pure TypeScript/JavaScript packages that don't rely on Node.js APIs. Packages that use native bindings, `eval()`, or dynamic `require()` won't work.

Universal forms (`"auto"`, `"all"`, `true`, or a `"*"` wildcard) skip packages
identified as Node native addons instead of trying to compile N-API binaries as
source. This lets a dependency's guarded optional native accelerator fall back
to its JavaScript implementation. A statically imported pure-source subpath of
such a package can still be compiled, but an actual `.node` edge fails. Naming
the addon package exactly still fails immediately with the native-addon
diagnostic.

#### `packageAliases`

`perry.packageAliases` maps exact module specifiers to replacement specifiers.
The same mapping applies to imports and all export-from forms (`export *`,
named re-exports and namespace re-exports). Rewritten dependencies retain
source declaration order for module initialization; requests that converge
on one target keep their first occurrence. Each specifier is mapped once.

#### `eval` and `strict`

`"eval": "error"` makes the build fail when the program or a package runs a text
known only at run time through `eval` or `Function`. `"strict": true` does this too,
and refuses dynamic imports and Node APIs that Perry does not have. The default is
`"eval": "defer"`. What the check sees and what it does not is in
[Limitations](../language/limitations.md#refusing-eval).

#### `dynamicCode`

A program with a run-time `new Function(...)` or `eval(...)` body (ajv and
fast-json-stringify generate theirs this way) links every runtime subsystem
such a body could name, because Perry cannot see what it will do. `perry.dynamicCode.exclude`
is a deny-list of subsystems the host knows its generated code never uses.
Nothing is excluded by default.

```json
{
  "perry": {
    "dynamicCode": { "exclude": ["intl", "temporal", "diagnostics", "ipc", "http2", "node-test"] }
  }
}
```

| Group | Left out |
|-------|----------|
| `intl` | `Intl` namespace, locale canonicalization |
| `temporal` | `Temporal` |
| `diagnostics` | heap snapshots, `process.report`, GC diagnostics |
| `ipc` | `process` IPC channel (`process.send`, `process.connected`) |
| `http2` | `node:http2` constant tables |
| `node-test` | the `node:test` runner |
| `url` | the WHATWG URL engine (`URL`, `node:url`) |

An unknown group, a non-array value or a subsystem dynamic code always needs
(`regex-unicode`, `json`, `math`, ...) fails the compile with the list of valid names.
The compile prints `Dynamic code: excluding <groups>`; with `-v` it also names
the excluded groups that are still linked because something other than a run-time
string selects them (see below).

An exclusion removes only what a run-time string would add. The paths it covers:

- dynamic code (`new Function`, `eval`);
- `process.getBuiltinModule(...)`;
- a `globalThis` value used with a run-time key, such as `globalThis[name]` or
  `Reflect.get(globalThis, name)`, which can name `Intl`, `Temporal`, `URL`, `process.send` and
  the like;
- a computed read on `Date` or `process`, such as `Date[key]` or `process[key]`. Excluding
  `temporal` removes what `Date[key]` needs for `toTemporalInstant`; excluding `diagnostics`
  removes what `process[key]` needs for `process.report`.

Check the run-time-key uses in your program (and its dependencies) before excluding a group:
a key that turns out to name an excluded member finds it absent.

A static use keeps its subsystem: `new Intl.NumberFormat(...)`, `toLocaleString`, a
`Temporal` reference (also `Reflect.get(globalThis, "Temporal")`, whose key is a literal),
`import "node:http2"`, `process.send` and the like link what they need whatever the list says.
So does a native addon that can reach the whole runtime, and a GC diagnostics variable such
as `PERRY_GC_LOG=1` set while compiling keeps `diagnostics`.

At run time an excluded subsystem is absent, not broken: `new Intl.X(...)`
inside the interpreted code throws a `TypeError` (the member is `undefined`),
`toLocaleString` falls back to its non-Intl form, `Temporal` is an empty object, and the
`node:test` runner is not linked. `process.getBuiltinModule("node:http2")` still returns the
module, but with `http2` excluded its constant tables (`http2.constants`, `sensitiveHeaders`)
are missing.
List a group only when the generated code does not use it.

#### `codegen`

Perry is an ahead-of-time compiler: it never runs a code string at runtime. Many libraries that would normally JIT a function from a schema or a config (`ajv`, `fast-json-stringify`, Prisma, Drizzle, …) ship a **build-time** mode that emits plain, eval-free source instead. The `codegen` field declares the commands that produce that source. Perry runs them **before** compiling, then compiles the generated output natively — so the shipped binary links no JavaScript engine.

```json
{
  "perry": {
    "codegen": [
      { "label": "ajv validators", "command": "node scripts/generate-validators.mjs" }
    ]
  }
}
```

Each entry is either a bare command string or an object with `command` (required) and an optional `label` shown in build output. Commands run in declaration order, with the working directory set to the folder containing this `package.json`, so relative script paths resolve as expected. If a command exits non-zero the build fails and prints its captured stdout/stderr.

**Security:** `codegen` is read **only** from the host project's `package.json` — never from a dependency's — so a transitive dependency can't smuggle in a build command (the same trust boundary as `compilePackages`). Skip the steps for a reproducible or sandboxed build (where the generated output is already committed) with `perry compile --no-codegen` or `PERRY_SKIP_CODEGEN=1`.

##### Worked example: `ajv/standalone`

`ajv` validates against a JSON Schema. Its default mode JITs the validator with `new Function`; its **standalone** mode emits the same validator as plain source. The generator script:

```js
// scripts/generate-validators.mjs
import Ajv from "ajv";
import standaloneCode from "ajv/dist/standalone/index.js";
import { writeFileSync } from "node:fs";

const schema = {
  $id: "Config",
  type: "object",
  properties: { host: {}, port: {} },
  required: ["host", "port"],
  additionalProperties: false,
};

const ajv = new Ajv({ code: { source: true } }); // standalone source
const moduleCode = standaloneCode(ajv, ajv.compile(schema));
writeFileSync(new URL("../generated/validator.cjs", import.meta.url), moduleCode);
```

Then import the generated validator like any other module:

```ts,no-test
import validate from "./generated/validator.cjs";
if (!validate(input)) throw new Error("invalid config");
```

`perry compile` runs the `codegen` step, ajv emits `generated/validator.cjs` (no `new Function`), and Perry compiles it natively. See `tests/parity/npm/ajv/ajv-standalone.ts` for a runnable, byte-parity-tested sample.

##### Same convention, other tools

The convention is library-agnostic — point a `codegen` command at any build-time generator and import its output:

| Tool | `command` | Output to import |
|------|-----------|------------------|
| **ajv** | `node scripts/generate-validators.mjs` (uses `ajv/standalone`) | generated validator module |
| **Prisma** | `prisma generate` | generated client |
| **Drizzle** | `drizzle-kit introspect` | generated schema/types |
| **kysely-codegen** | `kysely-codegen --out-file src/db.d.ts` | generated DB types |
| **Vue SFC** | `vue-tsc` / your SFC compile step | compiled `.vue` output |

Libraries that JIT at runtime with **no** standalone mode (e.g. `fast-json-stringify`, `find-my-way`) are handled separately — see the [`eval` / `new Function` strategy](https://github.com/PerryTS/perry/issues/1677).

#### `splash`

Configure a native splash screen for iOS and Android. The splash screen appears instantly during cold start, before your app code runs.

**Minimal (both platforms share the same splash):**

```json
{
  "perry": {
    "splash": {
      "image": "logo/icon-256.png",
      "background": "#FFF5EE"
    }
  }
}
```

**Per-platform overrides:**

```json
{
  "perry": {
    "splash": {
      "image": "logo/icon-256.png",
      "background": "#FFF5EE",
      "ios": {
        "image": "logo/splash-ios.png",
        "background": "#FFFFFF"
      },
      "android": {
        "image": "logo/splash-android.png",
        "background": "#FFFFFF"
      }
    }
  }
}
```

**Full custom override (complete control):**

```json
{
  "perry": {
    "splash": {
      "ios": {
        "storyboard": "splash/LaunchScreen.storyboard"
      },
      "android": {
        "layout": "splash/splash_background.xml",
        "theme": "splash/themes.xml"
      }
    }
  }
}
```

| Field | Description |
|-------|-------------|
| `splash.image` | Path to a PNG image, centered on the splash screen (both platforms) |
| `splash.background` | Hex color for the background (default: `#FFFFFF`) |
| `splash.ios.image` | iOS-specific image override |
| `splash.ios.background` | iOS-specific background color |
| `splash.ios.storyboard` | Custom LaunchScreen.storyboard (compiled with ibtool) |
| `splash.android.image` | Android-specific image override |
| `splash.android.background` | Android-specific background color |
| `splash.android.layout` | Custom drawable XML for `windowBackground` |
| `splash.android.theme` | Custom themes.xml |

**Resolution order** per platform:
1. Custom file override (storyboard / layout+theme)
2. Platform-specific image/color (`splash.{platform}.image`)
3. Universal image/color (`splash.image`)
4. No `splash` key → blank white screen (backward compatible)

## Using npm Packages

Perry natively supports many popular npm packages without any configuration:

```typescript
{{#include ../../examples/getting-started/npm_packages.ts}}
```

These are compiled to native code using Perry's built-in implementations. See [Standard Library](../stdlib/overview.md) for the full list.

For packages not natively supported, use `compilePackages` for pure TS/JS packages, or the JavaScript runtime fallback for complex packages.

## Project Structure

Perry is flexible about project structure. Common patterns:

```
my-project/
├── package.json
├── src/
│   └── index.ts
└── node_modules/      # Only needed for compilePackages
```

For UI apps:

```
my-app/
├── package.json
├── src/
│   ├── index.ts       # Main app entry
│   └── components/    # UI components
└── assets/            # Images, etc.
```

## Compilation

```bash
# Compile a file
perry src/index.ts -o build/app

# Compile with a specific target
perry src/index.ts -o build/app --target ios-simulator

# Debug: print intermediate representation
perry src/index.ts --print-hir
```

See [Compiler Flags](../cli/flags.md) for all options.

## Next Steps

- [CLI Commands](../cli/commands.md) — All compiler commands and flags
- [Supported Features](../language/supported-features.md) — What TypeScript features work
- [Standard Library](../stdlib/overview.md) — Supported npm packages
