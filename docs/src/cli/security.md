# Security

This page is for people who compile packages that others wrote. Perry can check what those
packages call while it builds, and can write files that help to check or confine the
finished program.

**The checks help you to notice a change in a dependency. They read the source, so they do
not see every call and they are no barrier.** For a barrier, use the operating system: a container, a user without
rights, a firewall.

| You want to | Use |
|---|---|
| choose which packages are compiled | [`compilePackages` and `allow`](#packages) |
| choose which packages may link native code | [`allow.nativeLibrary`](#packages), [`nativeAddons`](../packages/porting.md#native-addons) |
| notice programs that start other programs | [`lockdown`](#lockdown) |
| notice code that is run from a text | [`perry.eval = "error"`](../language/limitations.md#refusing-eval) |
| notice what each package calls | [`permissions`](#permissions) |
| notice the servers that a program names | [`allowedHosts`](#allowed-hosts) |
| see which Node.js functions each package calls | [`perry audit --sbom`](#sbom) |
| confine the finished program (macOS) | [`--emit-sandbox`](#emit-sandbox) |
| confine the build of native libraries (macOS) | [`PERRY_SANDBOX_BUILDRS`](#sandbox-buildrs) |
| check that a file is the one you built | [`--emit-attest`](#emit-attest) |

The settings below stand in the `perry` object of your project's `package.json`, not in the
one of a package. `perry install` also looks for known malware before it installs, see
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

`--lockdown` (`"lockdown": true`, `PERRY_LOCKDOWN=1`) stops the build when it finds

- a use of `child_process`, `cluster`, `Bun.spawn` or `node-pty`,
- a package with `perry.nativeLibrary`,
- or a call of a Node.js module by a computed name, such as `fs[name]()`.

The message lists each place. This helps you to notice such code; it is no barrier. `eval`
has [a setting of its own](../language/limitations.md#refusing-eval).

### Computed names

Without `lockdown`, `fs[name]()` is allowed, because packages such as `graceful-fs` need
it. To check for it without the rest of lockdown, set `"allowDynamicStdlibDispatch": false`.
The build then stops with error `U006` where it finds one.

Exceptions: a list of package names in `allowDynamicStdlibDispatch`, or the comment
`// @perry-allow-dynamic` above the line. The comment works only in your own files.

## Permissions

`permissions` names for each package the kinds of calls you expect from it. `"*"` stands for
all other packages, and an empty list means none. Your own code is not checked. This helps
you to notice a package that starts to do something new; it is no barrier.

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

| Name | For |
|---|---|
| `fs:read` | reading files |
| `fs:write` | writing and deleting files; copying, opening and renaming need both |
| `proc:env`, `proc:argv` | `process.env`, `process.argv` |
| `proc:exec` | `child_process`, `cluster`, `process.kill`, `Bun.spawn`, `node-pty` |
| `net:fetch` | `fetch()` |
| `net:connect` | connections of `http`, `https`, `http2`, `net` and `tls`, `WebSocket`, `EventSource`, `dns`; `dgram` needs both |
| `net:listen` | servers of `http`, `https`, `http2`, `net` and `tls` |
| `crypto` | `node:crypto`, `bcrypt`, `argon2` |
| `*` | everything |

Databases need `fs:read` and `fs:write`. What can do anything needs `*`: `node:vm`,
`bun:ffi`, `process.binding`, a module or a global loaded by a computed name, and a text
that is run and is not constant in the source, also in a `data:` address. A constant text given
to `eval`, `Function` or any `value.constructor(...)` needs what the text itself uses.

The check follows a function through imports, `require`, `import()`, other names,
destructuring, re-exports and `globalThis`. When a package passes a whole module on, such
as `use(fs)`, it needs every permission of that module. The check does not follow a global
object that is passed on, or a function that another package gives.

When the check finds a call without its name, the build stops and lists the package, the
call and the name. To start, set
`"*": []`, build, and allow what the list shows and you agree with.

### Program texts at run time {#permissions-texts}

A program can also reach `Function` or `eval` through a value, and then only the call shows it.
So when a linked package has no `*`, the program checks each text that arrives that way. It runs a
text when one of these is true:

- the build has read the text, and the text needs no permission;
- the call is in your own code or in a package with `*`, and the build sees that it calls `Function`
  or `eval`: by that name, by another name in the same file, as `value.constructor(...)`, or with
  `call`, `apply` or `Reflect`.

Any other text throws an `EvalError` that starts with `perry.permissions:` and shows the beginning of
the text. In your own code, call `Function` or `eval` by that name in the file that makes the text; a
function that you get from another file or keep in an object is not seen. A package that has to run
computed texts needs `*`.

Without `permissions`, or when every package has `*`, the program has no such check. A plugin built
with `--output-type dylib` has none of its own.

## Allowed hosts {#allowed-hosts}

```json
{ "perry": { "allowedHosts": ["api.example.com", "*.cdn.example.com", "https://api.acme.com/v1/*"] } }
```

The build stops when the check finds a connection to another server, or to a server known only
at run time. It looks at `fetch`, `WebSocket`, `EventSource`, `WebTransport`, `http`, `https`,
`http2`, `net`, `tls`, `dgram` and `Bun.connect`, in your own code too. A socket or a function
that is used in another way than a direct call counts as known only at run time. `"allowDynamicHosts": true` accepts the second kind. This helps you to notice a
new address; a firewall is the barrier.

| Pattern | Matches |
|---|---|
| `api.example.com` | this server, with any port and path |
| `*.cdn.example.com` | all names below it, not `cdn.example.com` itself |
| `https://api.acme.com/v1/*` | addresses that begin with this text |
| `*` | everything |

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

On macOS, `--emit-sandbox` (`"emitSandbox": true`) writes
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

`--emit-attest` (`"emitAttest": true`) writes `myapp.attest.json` with
the SHA-256 of the finished program, its size, the version of Perry, the commit and the time.

```bash
perry compile main.ts -o myapp --emit-attest
perry verify --attest ./myapp
```

`verify` calculates the hash again, without a network, and ends with code 1 if it differs.
The file is not signed: get it from a place that an attacker cannot change, or sign it
yourself.
