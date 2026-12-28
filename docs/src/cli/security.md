# Security

This page is for people who compile packages that others wrote. Perry can refuse to build
a program that does more than you allow, and can write files that help to check or confine
the finished program.

**These checks read the source; they are not a sandbox.** They find the plain ways to do
something. A package that hides what it does gets past them, and so does some ordinary
code; each section says what is not seen. Use them to notice a change in a dependency, and
use the operating system (a container, a user without rights, a firewall) as the barrier.

| You want to | Use |
|---|---|
| choose which packages are compiled | [`compilePackages` and `allow`](#packages) |
| choose which packages may link native code | [`allow.nativeLibrary`](#packages), [`nativeAddons`](../packages/porting.md#native-addons) |
| refuse programs that start other programs | [`lockdown`](#lockdown) |
| refuse code from a text | [`perry.eval = "error"`](../language/limitations.md#refusing-eval) |
| limit what each package calls | [`permissions`](#permissions) |
| limit the servers that `fetch` names | [`allowedHosts`](#allowed-hosts) |
| see which Node.js functions each package calls | [`perry audit --sbom`](#sbom) |
| confine the finished program (macOS) | [`--emit-sandbox`](#emit-sandbox) |
| confine the build of native libraries (macOS) | [`PERRY_SANDBOX_BUILDRS`](#sandbox-buildrs) |
| check that a file is the one you built | [`--emit-attest`](#emit-attest) |

The settings below stand in the `perry` object of your project's `package.json`. A package
cannot change them. `perry install` also looks for known malware before it installs, see
[Commands](commands.md#install).

## Packages

```json
{
  "perry": {
    "compilePackages": ["hono", "@noble/*"],
    "allow": {
      "compilePackages": ["hono", "@noble/*"],
      "nativeLibrary": ["@bloomengine/engine"]
    }
  }
}
```

- `compilePackages` names the packages to compile. Without it, Perry compiles every package
  that the program imports. With it, an import of another package stops the build.
- Each name must stand in `allow.compilePackages` too, or the build stops.
- A package that brings native code through `perry.nativeLibrary` must stand in
  `allow.nativeLibrary`. That code can do everything that your program can.

`"@scope/*"` means all packages of a scope and `"*"` all packages.
`PERRY_ALLOW_PERRY_FEATURES=1` allows every package for one build, and `0` allows none.

## Lockdown

`--lockdown` (`"lockdown": true`, `PERRY_LOCKDOWN=1`) stops the build when the program

- calls `child_process`,
- links a package with `perry.nativeLibrary`,
- or calls a Node.js module by a computed name, such as `fs[name]()`.

The message lists each place. Not seen: a function taken out of a CommonJS `require`, as in
`const { execSync } = require("child_process")`. Lockdown does not refuse `eval`; set
[`eval`](../language/limitations.md#refusing-eval) for that.

### Computed names

Without `lockdown`, `fs[name]()` is allowed, because packages such as `graceful-fs` need
it. It can only reach functions of that module. To refuse it without the rest of lockdown,
set `"allowDynamicStdlibDispatch": false`. The build then stops with error `U006`.

Exceptions: a list of package names in `allowDynamicStdlibDispatch`, or the comment
`// @perry-allow-dynamic` above the line. The comment works only in your own files.

## Permissions

`permissions` says for each package what it may call. `"*"` stands for all others, and an
empty list allows nothing. Your own code may do everything.

```json
{
  "perry": {
    "permissions": {
      "axios": ["net:fetch"],
      "@scope/config": ["fs:read", "proc:env"],
      "*": []
    }
  }
}
```

| Name | Allows these calls, and only these are refused without it |
|---|---|
| `fs:read` | `fs.readFileSync`, `fs.existsSync` |
| `fs:write` | `fs.writeFileSync`, `appendFileSync`, `mkdirSync`, `unlinkSync` |
| `proc:env`, `proc:argv` | `process.env`, `process.argv` |
| `proc:exec` | `child_process` |
| `net:fetch` | `fetch()` |
| `net:listen` | `net.createServer` |
| `*` | everything |

The build stops with a list of each package, call and missing name. To start, set
`"*": []`, build, and allow what the list shows and you agree with.

Everything else passes without a message. That includes:

- the rest of `fs`, such as `rmSync`, `readdirSync`, `statSync`, the functions with a callback
  and `fs/promises`;
- `net.connect`, `http`, `https`, `tls`, `WebSocket` and `globalThis.fetch`;
- `node:crypto`;
- a function kept in a variable, or taken out of a CommonJS `require`.

The names `net:connect` and `crypto` exist, but the usual calls (`net.connect`,
`crypto.randomBytes`, `crypto.createHash`) pass without them.

## Allowed hosts {#allowed-hosts}

```json
{ "perry": { "allowedHosts": ["api.example.com", "*.cdn.example.com", "https://api.acme.com/v1/*"] } }
```

The build stops when a `fetch()` that the check sees names another server, or a server known
only at run time. `"allowDynamicHosts": true` accepts the second kind.

| Pattern | Matches |
|---|---|
| `api.example.com` | this server, with any port and path |
| `*.cdn.example.com` | all names below it, not `cdn.example.com` itself |
| `https://api.acme.com/v1/*` | addresses that begin with this text |
| `*` | everything |

This check sees less than the others. It misses `fetch` inside an arrow function or a
callback, `await fetch()`, `http`, `https`, `tls`, `WebSocket` and most calls of `net`.
Use a firewall if the program must not reach other servers.

## Which functions a package calls {#sbom}

Every compile writes `audit.json` to the [cache directory](cache-dir.md): for each source
file, its package and the Node.js functions it calls.

```bash
perry audit --sbom                 # as text, by package
perry audit --sbom --format json > before.json
```

The order is always the same, so you can compare the lists before and after an update with
`diff`. The list does not contain addresses or the functions of native libraries.

## Sandbox profile (`--emit-sandbox`) {#emit-sandbox}

On macOS, `--emit-sandbox` (`"emitSandbox": true`, `PERRY_EMIT_SANDBOX=1`) writes
`myapp.sandbox` next to the program. Run it with:

```bash
perry compile main.ts -o myapp --emit-sandbox
sandbox-exec -f myapp.sandbox ./myapp
```

The profile denies everything that the program does not seem to need:

| The program | The profile allows |
|---|---|
| imports `child_process` | starting programs |
| imports a network module, or uses `fetch` or `WebSocket` | the network |
| imports `fs` | writing below `/tmp` and the temporary folders |
| always | reading the files of the system |

Read it and change it to fit; it is a first version for you to edit. On other systems the
flag only prints a note.

## Building native libraries (`PERRY_SANDBOX_BUILDRS`) {#sandbox-buildrs}

A package with Rust sources runs its `build.rs` on your computer while you compile. On
macOS, `PERRY_SANDBOX_BUILDRS=1` runs that build without a network and lets it write only to
its build directory, `~/.cargo`, `~/.rustup` and `/tmp`. Download the crates before:

```bash
cargo fetch --manifest-path node_modules/@foo/native-bar/Cargo.toml
PERRY_SANDBOX_BUILDRS=1 perry compile main.ts -o myapp
```

`"allowUnsandboxedBuild": ["@vendor/package"]` exempts a package that needs the network. On
Linux and Windows the variable does nothing.

## Checking a program (`--emit-attest`) {#emit-attest}

`--emit-attest` (`"emitAttest": true`, `PERRY_EMIT_ATTEST=1`) writes `myapp.attest.json` with
the SHA-256 of the finished program, its size, the version of Perry, the commit and the time.

```bash
perry compile main.ts -o myapp --emit-attest
perry verify --attest ./myapp
```

`verify` calculates the hash again, without a network, and ends with code 1 if it differs.
The file is not signed: get it from a place that an attacker cannot change, or sign it
yourself.
