# Perry

Perry compiles TypeScript and JavaScript to native programs. The result is one file that
runs without Node.js and without a JavaScript engine inside. This book is for people who
write programs with Perry, who connect native libraries to it, or who work on Perry
itself.

```typescript
{{#include ../examples/getting-started/intro_hello.ts}}
```

```bash
perry hello.ts -o hello
./hello
```

## Where to start

- **New here?** [Install Perry](getting-started/installation.md), then write
  [your first program](getting-started/hello-world.md).
- **You have a Node.js program?** Read [Node.js modules](stdlib/node-modules.md) and
  [npm packages](packages/porting.md), then run `perry check src/`.
- **You want an app with windows and buttons?** See [Native UI](ui/overview.md) and the
  [platforms](platforms/overview.md).
- **You want to call C, Rust or Swift code?** See
  [Native files](language/native-files.md) and
  [native bindings](native-libraries/overview.md).
- **You want to change Perry?** See [Architecture](contributing/architecture.md).

## What works

| | |
|---|---|
| Language | Most of TypeScript and JavaScript. [What works](language/supported-features.md) |
| Node.js | Every built-in module can be imported; a few are partial. [Node.js modules](stdlib/node-modules.md) |
| npm packages | Compiled from their JavaScript. [npm packages](packages/porting.md) |
| Bun | The `Bun` object, with the APIs that Perry has. [Bun programs](cli/bun-platform.md) |
| User interface | Native controls on desktop, phone, watch and TV; HTML on the web. [Native UI](ui/overview.md) |
| Threads | Functions on all processor cores, checked while compiling. [Threads](threading/overview.md) |
| Platforms | macOS, Windows, Linux, iOS, visionOS, tvOS, watchOS, Android, Wear OS, HarmonyOS, web, WASI. [Platforms](platforms/overview.md) |

## What does not work

- Perry does not check types unless you ask for it with `--type-check`.
- A program cannot load JavaScript files or plugins that were not there when you
  compiled it.
- The methods of built-in prototypes cannot be replaced, and decorators cannot replace
  a class or a method.
- Addons for V8 or NAN do not work. Node-API addons do, if you allow them.

[What does not work](language/limitations.md) has the full list with ways around it.

## How it works

Perry reads the source with [SWC](https://swc.rs/), analyzes the whole program,
translates it to [LLVM](https://llvm.org/) and links the result with its own runtime,
which holds the garbage collector, the event loop and the Node.js modules. Only the parts
of the runtime that the program uses are linked. Types are not needed at run time, so
they are removed.
