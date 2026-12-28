# Native Layout Values

`perry/native` has number types of a fixed size, such as `u8` and `i64`, and records that are laid
out like a C struct. You need them to pass values to a [native binding](../native-libraries/overview.md).
For fast code with its own memory, write a [native file](native-files.md) instead.

## Numbers

Each name is a type and also a function that checks a value:

```typescript,no-test
import { u8, u16, i64, f32 } from "perry/native";

const port: u16 = u16(8080);
const offset: i64 = i64(12);     // a bigint
const gain = f32(0.1);           // rounded to 32 bits
u8(300);                         // throws a RangeError
```

| Type | What it holds |
|---|---|
| `i8`, `i16`, `i32` | Signed integers |
| `u8` or `byte`, `u16`, `u32` | Unsigned integers |
| `i64`, `u64` | 64-bit integers, as a `bigint` |
| `isize`, `usize` | Integers of the size of a pointer, as a `number` |
| `f32`, `f64` | Floating-point numbers |

- An integer function takes only whole numbers in its range. `f32` and `f64` refuse `NaN` and infinity.
- A value that is not a number throws a `TypeError`, one that does not fit a `RangeError`.
- `i64` and `u64` take a `number` or a `bigint`. `isize` and `usize` refuse numbers above
  `Number.MAX_SAFE_INTEGER`.
- Arithmetic does not change: the sum of two `u8` values is an ordinary `number` and can be 300.

`PerryI32`, `PerryU64` and the like are old names of these types. `PerryU64` and `PerryI64` are
numbers, not `bigint`.

## Records

> `pod<T>`, `PodView` and `NativeArena` are deprecated. A [native file](native-files.md) does the
> same with ordinary classes, `alloc`, `arena` and `free`, is faster, and also runs in Node.js.

`pod<T>` is an object that Perry lays out like a C struct, with the fields in the order in which you
write them:

```typescript,no-test
import { type pod, type PodView, NativeArena, sizeof, offsetof, u32, u64, f32 } from "perry/native";

type Header = pod<{ flags: u32; sequence: u64; gain: f32 }>;

const header: Header = { flags: u32(1), sequence: u64(7), gain: f32(0.5) };
console.log(sizeof<Header>(), offsetof<Header>("sequence"));

const arena = NativeArena.alloc(sizeof<Header>() * 16);
const headers: PodView<Header> = arena.podView(0, 16);
arena.dispose();
```

- Fields are the number types above, `number`, and other `pod` records. Strings, arrays, functions and
  class instances are compile errors.
- Assigning a record, or passing it to a function, copies it.
- `sizeof`, `alignof` and `offsetof` are constants that Perry computes when it compiles.
- The byte order is that of the processor. To store or send data, use a `DataView`.
- A `PodView` reads the memory of its arena; you cannot write through it. Using it after `dispose()`
  throws an error.

A native binding can take a record as an argument, see
[Records](../native-libraries/manifest-v1.md#records) in the manifest.
