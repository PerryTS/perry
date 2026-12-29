# Native Bindings

A native binding is an npm package that brings compiled code, usually Rust, into your
program. You need one for something that JavaScript cannot do itself, such as an embedded
database or an API of the phone. Most npm packages need no binding:
[Perry compiles their source](../packages/porting.md).

## Use a binding

```bash
npm install @perryts/tursodb
```

A binding can do everything that your program can, so you allow each one in `package.json`:

```json
{
  "perry": {
    "allow": { "nativeLibrary": ["@perryts/tursodb"] }
  }
}
```

Then import it like any other package. Without the entry, the build stops and names the
package. A package that brings its Rust source and no ready-made library also needs
[Rust](https://rustup.rs) on the machine that builds; the first build then takes longer.

The binding becomes part of your program. Nothing is loaded at run time, and there is no
file to ship next to it.

## Packages that Perry has built in

Perry brings its own version of [a few packages](../packages/porting.md#packages-that-perry-replaces)
that contain native code, such as `bcrypt` and `better-sqlite3`. `perry native list` prints
them all. They cover the common functions of the package, not every one.

Perry uses its own version even if the package is installed, and prints a note then. With
`PERRY_REQUIRE_FAITHFUL_BINDINGS=1` the build stops instead. To compile the installed package,
add it to [`compilePackages`](../packages/porting.md).

## Choose a Cargo feature of a binding

If a binding is built from source, `perry.toml` can choose its Cargo features:

```toml
[native-library."@bloomengine/engine"]
default-features = false
features = ["renderer2d"]
```

## Example: ask for a review in the app store

[`perry-appstore-review`](https://github.com/PerryTS/appstorereview) shows the rating dialog of
iOS, macOS and Android. It is not on npm, so clone it and install it from the directory:

```bash
git clone https://github.com/PerryTS/appstorereview.git vendor/appstorereview
npm install ./vendor/appstorereview
```

Add `perry-appstore-review` to `perry.allow.nativeLibrary`, and call it:

```text
import { requestReview } from "perry-appstore-review";

await requestReview();
```

The system decides whether the dialog appears, and does not tell you whether the user left a
review. On Android the app also needs the Gradle dependency
`com.google.android.play:review`. The package has no version for Linux, Windows and the web.

## See also

- [Write a binding](authoring-guide.md)
- [Functions for bindings (`perry-ffi`)](abi.md)
- [The manifest](manifest-v1.md)
- [Native files](../language/native-files.md): fast code without Rust, in TypeScript
- [WebAssembly components](components.md): foreign code that runs with limits
