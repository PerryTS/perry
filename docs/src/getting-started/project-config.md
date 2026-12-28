# Projects

A single file needs no configuration. This page is for programs with several files, npm
packages or an app to publish.

```bash
perry init my-app
cd my-app
perry run .
```

`perry init` creates:

| File | What it is for |
|---|---|
| `src/main.ts` | The program. Everything it imports is compiled too. |
| `perry.toml` | Name, version, entry file, icons, signing, one section for each platform. See the [perry.toml reference](../cli/perry-toml.md). |
| `package.json` | npm packages, and in the `perry` object the rules for compiling them. See the [package.json reference](../cli/package-json.md). |
| `tsconfig.json` | Settings for your editor and for `--type-check`. Perry itself reads `paths`, `baseUrl` and `jsxImportSource`. |
| `.perry/types/` | Types of the `perry/…` modules, for your editor. |

## Add an npm package

```bash
npm install hono
```

A new project starts with an empty list of packages to compile, so name each package that
you trust, twice:

```json
{
  "perry": {
    "compilePackages": ["hono"],
    "allow": { "compilePackages": ["hono"] }
  }
}
```

If you remove `compilePackages` from the file, Perry compiles every package that the
program imports. [npm packages](../packages/porting.md) explains both, and what to do when
a package does not compile.

## Build for others

```bash
perry compile src/main.ts -o my-app                    # this computer
perry compile src/main.ts -o my-app --target linux     # another platform
perry publish                                          # sign and publish
```

The program does not need `node_modules` when it runs. It does need the files that it
reads, unless you put them inside with [`--embed`](../cli/embedding.md).

## Next

- [Commands](../cli/commands.md) and [compiler flags](../cli/flags.md)
- [Platforms](../platforms/overview.md)
- [Security](../cli/security.md): limits for what packages may do
