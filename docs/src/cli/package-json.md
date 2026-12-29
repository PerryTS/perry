# package.json reference

The `perry` object of `package.json` says how Perry compiles a program and what its
packages may do. Perry reads it only from the `package.json` of your project, never from
that of a package. Name, version, icons and signing belong in
[`perry.toml`](perry-toml.md).

```json
{
  "name": "my-app",
  "perry": {
    "compilePackages": ["hono", "@noble/*"],
    "allow": { "compilePackages": ["hono", "@noble/*"] },
    "eval": "error"
  }
}
```

A flag wins over its environment variable, and the variable over the files. Where both
files have a setting, `perry.toml` wins.

## All settings

| Key | Value | What it does |
|---|---|---|
| `compilePackages` | names, `"auto"` or `false` | npm packages to compile. Without the key: all that the program imports. See [npm packages](../packages/porting.md). |
| `allow` | `{ "compilePackages": [], "nativeLibrary": [] }` | Packages that may be compiled, and that may link native code. See [Security](security.md#packages). |
| `nativeAddons` | names | Packages whose Node-API addons (`.node` files) may run. See [Native addons](../packages/porting.md#native-addons). |
| `nativeAddonPaths` | paths | Single `.node` files of the project that may run. |
| `nativeAddonFiles` | `{ "package": ["path"] }` | More files or folders of an addon package to ship with it. Perry leaves out what looks like source, documentation or a build script. |
| `packageAliases` | `{ "from": "to" }` | Imports `to` wherever the source says `from`. |
| [`jsx`](#jsx) | `"solid"`, `"default"` or `{ "runtime": "…" }` | How JSX is compiled. |
| [`codegen`](#codegen) | commands | Commands to run before each compile. |
| `define` | `{ "NAME": value }` | Replaces a name by a value. See [Build-time values](build-values.md). |
| `embed` | patterns | Files to put inside the program. See [Embedding files](embedding.md). |
| `eval` | `"defer"`, `"error"` | `"error"` refuses code from a text known only at run time. See [Refusing code run from text](../language/limitations.md#refusing-eval). |
| `dynamicImport` | `"defer"`, `"error"` | `"error"` is `--strict-dynamic-import`. |
| `strict` | `true` | Both of the above and `--strict-unimplemented`. |
| [`dynamicCode`](#dynamiccode) | `{ "exclude": [] }` | Leaves parts of the runtime out of programs that run code from text. |
| `lockdown`, `permissions`, `allowedHosts`, `allowDynamicHosts`, `allowDynamicStdlibDispatch`, `allowUnsandboxedBuild`, `emitAttest`, `emitSandbox` | | See [Security](security.md). |
| `fastMath`, `fpContract` | `true`; `"off"`, `"on"`, `"fast"` | See [Faster arithmetic](performance.md#fast-math). |
| `cacheDir` | directory | See [Cache directory](cache-dir.md). |
| `update` | object | See [Updates in your apps](../updater/overview.md). |
| [`splash`](#splash) | object | The picture that a phone shows while the app starts. |

## jsx

Without a setting, `.tsx` and `.jsx` files use Perry's own `jsx()` function. If the nearest
`tsconfig.json` sets `jsxImportSource` to `@opentui/solid` or `perry-solid`, Perry compiles
Solid's JSX. Each package can have its own `tsconfig.json`.

```json
{ "perry": { "jsx": { "runtime": "@opentui/solid" } } }
```

names a Solid renderer for all files. `"solid"` means `perry-solid`, and `"default"` turns
Solid off. `[perry] jsx` in `perry.toml` does the same.

## codegen

Some libraries write a function as text while the program runs. Many of them can write it
to a file before you compile, which is faster and needs no `eval`. `codegen` names the
commands that do so:

```json
{
  "perry": {
    "codegen": [
      { "label": "ajv validators", "command": "node scripts/generate-validators.mjs" }
    ]
  }
}
```

They run in this order, in the directory of the `package.json`, before every compile. If
one fails, the compile fails. An entry can also be only the command. `--no-codegen` skips
them.

For [ajv](https://ajv.js.org/standalone.html) the script is:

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

const ajv = new Ajv({ code: { source: true } });
const code = standaloneCode(ajv, ajv.compile(schema));
writeFileSync(new URL("../generated/validator.cjs", import.meta.url), code);
```

The program imports the file like any other:

```ts,no-test
import validate from "./generated/validator.cjs";
if (!validate(input)) throw new Error("invalid config");
```

The same works for `prisma generate`, `drizzle-kit introspect`, `kysely-codegen` or a
compiler for `.vue` files.

## dynamicCode

A program that runs code from a text, as ajv does without `codegen`, links every part of
the runtime that such code could name. `exclude` leaves parts out that your code never
uses, and makes the program smaller:

```json
{ "perry": { "dynamicCode": { "exclude": ["intl", "temporal"] } } }
```

| Name | What is left out |
|---|---|
| `intl` | `Intl`, locale names |
| `temporal` | `Temporal` |
| `diagnostics` | heap snapshots, `process.report`, reports of the garbage collector |
| `ipc` | `process.send`, `process.connected` |
| `http2` | the constant tables of `node:http2` |
| `node-test` | the runner of `node:test` |
| `url` | `URL`, `node:url` |

What the source itself names stays: `new Intl.NumberFormat()` in a file keeps `intl`. Only
what a text, a computed key such as `globalThis[name]`, or `process.getBuiltinModule()`
would reach is left out. There, `Intl.NumberFormat` is `undefined` and `Temporal` is an
empty object. `-v` shows the names that stay in spite of the list. A wrong name stops the
compile.

## splash

The picture that iOS and Android show while the app starts:

```json
{
  "perry": {
    "splash": {
      "image": "logo/icon-256.png",
      "background": "#FFF5EE",
      "android": { "image": "logo/splash-android.png" }
    }
  }
}
```

| Key | What it is |
|---|---|
| `image` | PNG in the middle of the screen |
| `background` | Color as `#RRGGBB` (default: `#FFFFFF`) |
| `ios`, `android` | Objects with their own `image` and `background`, which win over the common ones |
| `ios.storyboard` | Your own `LaunchScreen.storyboard`, used instead of the picture |
| `android.layout`, `android.theme` | Your own drawable for the window background and `themes.xml` |

Without `splash` the screen is white.
