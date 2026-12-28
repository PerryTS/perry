# Perry

**Write TypeScript. Ship native.**

Perry compiles TypeScript and JavaScript to native programs for macOS, Windows, Linux,
iOS, Android, watchOS, tvOS and the web. The result is one file that runs without
Node.js, without a browser engine and without a JavaScript engine inside.

[![Latest release](https://img.shields.io/github/v/release/PerryTS/perry?display_name=tag)](https://github.com/PerryTS/perry/releases/latest)
[![Join the Perry Discord community](https://img.shields.io/badge/Discord-Join%20the%20community-5865F2?logo=discord&logoColor=white)](https://discord.gg/chEmpGdTtZ)

[Website](https://perryts.com) · [Documentation](https://perryts.github.io/perry/) · [Showcase](https://perryts.com/showcase) · [Examples](https://github.com/PerryTS/perry-examples)

## Get started

```bash
npm install -g @perryts/perry     # macOS, Linux and Windows
                                  # or: brew install perryts/perry/perry
                                  # or: winget install PerryTS.Perry
perry doctor                      # checks that the computer has a linker
```

Save this as `hello.ts`:

```typescript
const names = ["Ada", "Grace"];
for (const name of names) console.log(`Hello, ${name}!`);
```

```bash
perry compile hello.ts -o hello
./hello
```

The [installation guide](https://perryts.github.io/perry/getting-started/installation.html)
has the other ways to install Perry and what each system needs.

## What works

- **TypeScript and JavaScript**: classes, generators, `async`, modules, `Proxy`,
  `Symbol`, regular expressions. See
  [what works](https://perryts.github.io/perry/language/supported-features.html).
- **Node.js**: every built-in module can be imported, among them `fs`, `http`, `net`,
  `crypto`, `stream`, `child_process` and `worker_threads`. A few only have part of their
  functions. See [Node.js modules](docs/src/stdlib/node-modules.md).
- **npm packages**: Perry compiles the JavaScript of the packages you import. See
  [npm packages](https://perryts.github.io/perry/packages/porting.html).
- **Native user interfaces**: `perry/ui` uses the controls of the system (AppKit, UIKit,
  Android views, Win32, GTK4), and HTML elements on the web. See
  [Native UI](https://perryts.github.io/perry/ui/overview.html).
- **Threads**: `parallelMap`, `parallelFilter` and `spawn` run code on all processor
  cores. See [Threads](https://perryts.github.io/perry/threading/overview.html).

## What does not work

- Types are not checked while compiling, unless you pass `--type-check`.
- A program cannot load JavaScript files that were not there when it was compiled, so
  plugins installed later do not work.
- V8 and NAN addons do not work. Node-API addons (`.node` files) work if you allow them.
- Methods of built-in prototypes, such as `Array.prototype.push`, cannot be replaced.
- There is no debugger protocol, and `node:repl` is only a shell.
- Apple targets need a Mac to build on, and not every widget exists on every platform.

The full list is in
[what does not work](https://perryts.github.io/perry/language/limitations.html).

## Speed

A program starts without loading an engine and without warming up. How fast it then runs
depends on the code: Perry wins some benchmarks against Node.js and Bun and loses others.

<details>
<summary><b>Results of the published suite</b></summary>

<!-- public-node-bun:start -->
Generated from [`public-node-bun-v1.json`](https://github.com/PerryTS/perry/blob/8c2476b936/benchmarks/results/public-node-bun-v1.json) at Perry commit `b77aba63433b`.
Lower wall-clock median is better; every row includes complete raw samples and passed correctness checks. Medians within 5% of a peer count as a tie with it.

| Benchmark | Perry | Node.js | Bun | Result | What it tests |
|---|---:|---:|---:|---|---|
| modulo_loop | 93 ms | 95 ms | 95 ms | tie | Integer-modulo accumulation loop (microbenchmark) |
| method_calls | 35 ms | 11 ms | 8 ms | loss vs both | Class method dispatch |
| closure | 47 ms | 49 ms | 49 ms | tie | Closure creation and invocation |
| binary_trees | 13 ms | 6 ms | 6 ms | loss vs both | Tree allocation and traversal |
| string_concat | 6 ms | 31 ms | 5 ms | mixed | String append loop |
| prime_sieve | 6 ms | 5 ms | 5 ms | loss vs both | Sieve of Eratosthenes |
| mandelbrot | 25 ms | 24 ms | 29 ms | mixed | Complex-number iteration |
| matrix_multiply | 19 ms | 33 ms | 33 ms | win vs both | Matrix multiplication |
| json_roundtrip | 144 ms | 379 ms | 219 ms | win vs both | Parse and stringify ~1 MB JSON |

<!-- public-node-bun:end -->

</details>

[benchmarks/README.md](benchmarks/README.md) explains how they are measured and how to
run them yourself.

## Built with Perry

Real products, shipping today:

| Project | What it is | Platforms |
|---------|-----------|-----------|
| [**Bloom Engine**](https://bloomengine.dev) | Native TypeScript game engine — Metal, DirectX 12, Vulkan, OpenGL | macOS, Windows, Linux, iOS, tvOS, Android |
| [**Mango**](https://github.com/MangoQuery/app) | Native MongoDB GUI | macOS, Windows, Linux, iOS, Android |
| [**Hone**](https://hone.codes) | AI-powered native code editor with terminal, Git, and LSP | macOS, Windows, Linux, iOS, Android, Web |
| [**dB Meter**](https://dbmeter.app) | Real-time sound level measurement at 60 fps | iOS, macOS, Android |

<p align="center">
  <img src="docs/images/showcase/mango-explorer.png" width="400" alt="Mango — native MongoDB GUI built with Perry" />
  <img src="https://hone.codes/screenshot.png" width="400" alt="Hone — AI code editor built with Perry" />
</p>

More in the [showcase](https://perryts.com/showcase) — built something with Perry? Open a PR and add it.

## Documentation

The [documentation](https://perryts.github.io/perry/) has three parts:

- **Use Perry**: [installation](https://perryts.github.io/perry/getting-started/installation.html),
  [platforms](https://perryts.github.io/perry/platforms/overview.html),
  [commands](https://perryts.github.io/perry/cli/commands.html) and the
  [standard library](https://perryts.github.io/perry/stdlib/overview.html).
- **[Native libraries and plugins](https://perryts.github.io/perry/native-libraries/overview.html)**:
  use C, Rust or Swift code from TypeScript.
- **Work on Perry**: [architecture](docs/src/contributing/architecture.md),
  [building from source](docs/src/contributing/building.md) and
  [releases](docs/src/contributing/releasing.md).

## Community

Perry is built in the open — come say hi:

- 💬 **[Join the Discord](https://discord.gg/chEmpGdTtZ)** — get help, share what you're building, and talk directly to the people building Perry
- 🐛 [Issues](https://github.com/PerryTS/perry/issues) — bug reports and feature requests
- 🚀 [Showcase](https://perryts.com/showcase) — apps the community is shipping

## Privacy

Perry sends no telemetry unless you say yes when it asks on the first run, or turn it on in
`~/.perry/config.toml`. `PERRY_NO_TELEMETRY=1` and `CI=true` always keep it off. What can be
sent never contains file paths or project names, and code only as a short fragment without
its names and texts. [Privacy and telemetry](docs/src/cli/telemetry.md) lists every field.

## Sponsors

Perry's development is backed by our sponsors. 🙏

<p align="center">
  <a href="https://www.skelpo.com">
    <img src="docs/images/sponsors/skelpo-logo.svg" width="360" alt="Skelpo — premium sponsor" />
  </a>
</p>
<p align="center">
  <strong>💎 <a href="https://www.skelpo.com">Skelpo</a> — Premium Sponsor</strong>
</p>

Want to support Perry and see your logo here? Get in touch via [perryts.com](https://perryts.com).

## License

MIT
