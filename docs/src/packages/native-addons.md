# Packages with a native addon

Some npm packages bring compiled code in a `.node` file: `argon2`, `bcrypt`, `sharp`,
`better-sqlite3`, `@parcel/watcher` and others. Perry has no version of its own of them. Your program
uses the package from npm, and Perry ships its `.node` file with the program.

This works for packages that use **Node-API**, on macOS, Linux and Windows.

## Name the package in package.json

Install the package, then name it twice. `nativeAddons` lets its addon run, and `compilePackages` lets
Perry compile its JavaScript, together with the packages that it loads:

```json
{
  "perry": {
    "nativeAddons": ["argon2"],
    "compilePackages": ["argon2", "@phc/format", "node-gyp-build"],
    "allow": { "compilePackages": ["argon2", "@phc/format", "node-gyp-build"] }
  }
}
```

If the lines are missing, the build stops and prints them. For these packages they are:

| `nativeAddons` | `compilePackages` and `allow.compilePackages` |
|---|---|
| `argon2` | `argon2`, `@phc/format`, `node-gyp-build` |
| `bcrypt` | `bcrypt`, `node-gyp-build` |
| `better-sqlite3` | `better-sqlite3` |
| `sharp` | `sharp`, `@img/colour`, `@img/sharp-darwin-arm64`, `detect-libc`, `semver` |
| `@parcel/watcher` | `@parcel/watcher`, `detect-libc`, `is-extglob`, `is-glob`, `picomatch` |

The name `@img/sharp-darwin-arm64` is for a Mac with an Apple chip. Others are
`@img/sharp-linux-x64`, `@img/sharp-linux-arm64` and `@img/sharp-win32-x64`.

An addon can do everything that your program can. Name only packages that you trust.

## Ship the folder next to the program

Perry writes two things: the program, and the folder `<program>.perry-native` with the addon and the
libraries that it loads. **Ship both, side by side.** `node_modules` is not needed.

npm must have installed the file for the system that you build for. To build for another system,
install the package for that system first, for example with `npm install --os=linux --cpu=x64`.

## Where it does not work

- On iOS, Android, HarmonyOS, tvOS, visionOS and watchOS, and in a fully static program
  (`--target linux-musl`). The build stops and says so.
- In a web page and in WASI, unless you have a
  [WebAssembly build of the addon](../platforms/wasi.md#node-api-addons).
- With addons for V8, NAN or libuv.
- With an `import` of a `.node` file. Load it with `require`, in CommonJS or through
  `createRequire(import.meta.url)`. The name may be computed when the addon is in the package or in
  one of its dependencies.

Without an addon you can use `node:sqlite` for SQLite, and `argon2` and `scrypt` of `node:crypto` for
passwords. They are part of Perry on every system.

## `@parcel/watcher` on Windows

The package has these faults there, with Node.js too:

- A file written right after `subscribe()` can be missed. Wait a second.
- Under load, `unsubscribe` of the last subscription and then a new `subscribe` can hang.
- Snapshots fail in a folder with a non-ASCII letter in its name.
- About 508 snapshots exhaust the open files of the process.
