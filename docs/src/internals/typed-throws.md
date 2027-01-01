# Where a thrown value comes from

Runtime code throws through one of four functions, chosen by who made the value. The build then
derives what each runtime function can throw. Read this before you throw from the runtime, the
standard library or an extension crate.

| Function | Use it for |
|---|---|
| `throw_core(CoreError)` | A new error made by one of the core error constructors |
| `rethrow_caught(Caught)` | A value that `catch_thrown` returned |
| `throw_program_value(f64)` | A value that the program supplied, as an argument or stored |
| `throw_open(f64)` | Anything else: an object from a hook, a marker, or a place that mixes origins |

Do not call `js_throw`. It belongs to compiled code, and `lint` refuses it in the runtime, the
standard library and the extensions.

- When in doubt use `throw_open`. A slot that can hold values of several origins stays open, such as
  `AbortSignal.reason` or the reason of a rejected Promise.
- `Caught` does not root its value. Use the rooted form when you keep it across an allocation.
- `catch_js_throw` returns only the value, for Promise rejections and callbacks. That does not give
  the value a new origin.

## The class of an entry

The [sidecar](https://github.com/PerryTS/perry/blob/main/crates/perry-gc-effects/README.md) has the
columns `throw_class`, `passes` and `births_native`. The class is the most that the runtime **itself** can throw when
that function is called:

`none` < `core` < `passes` < `open`

`rethrow_caught` adds nothing. A call into JavaScript adds nothing either, because the program
throws there; the rest of the function still counts, such as an error about an argument before the
callback. An unknown indirect call makes the class `open`.

## Declaring a value that passes through

A function that throws its own argument says so:

```rust,ignore
crate::fn_info!(#[realm(throws = passes(1))] declare
#[unsafe(no_mangle)]
pub extern "C" fn entry(value: f64, message: f64) -> f64 {
    // Throws `message` unchanged; other paths may throw through other functions.
    implementation(value, message)
}
);
```

The number is the position of the Rust argument, starting at zero. The declaration produces no code.
A built-in that has an `fn_info!` record carries `throws = passes(0)` there. For a stored value
write `throws = passes(Source.path, 0)`, and only when **every** writer of that slot stores this
argument. Several go into braces, separated by semicolons.

The build checks it:

- a path from an exported function to `throw_program_value` without a declaration fails, and names
  the function;
- a declaration whose body never throws such a value fails too;
- a declaration on an argument holds only for that function. A caller without one is `open`. A
  declaration on a stored value also holds for callers.

Only crates that are linked with `perry-runtime` are read, so a change in a compiler crate does not
rebuild the runtime.

The analysis of whole programs does not use these columns. A program with dynamic code must still
treat a caught value as any value.

To list the class of every exported function:

```sh
perry-gc-effects throw-census --archive <runtime.a> --archive <stdlib.a> --out census.tsv
```

Its column `without_indirect` shows the class without the unknown indirect calls. It tells you where
declaring targets could help, and proves nothing.
