# @perryts/native

Structs, contiguous arrays, arenas and explicit `free` for TypeScript. The
package is plain TypeScript and runs in Node.js, Bun and
[Perry](https://github.com/PerryTS/perry).

```ts
import { alloc, u32, type u64 } from "@perryts/native"

class Slot {
  key: u64 = 0n
  off: u32 = 0
  len: u32 = 0
  get end(): u32 { return this.off + this.len }
}

function build(n: u32): u32 {
  using slots = alloc(Slot, n)   // freed at the end of the block
  const first = slots[0]         // a reference, not a copy
  first.key = 42n
  first.len = 16
  return first.end
}
```

## API

| | |
| --- | --- |
| `alloc(Slot, n)` | `n` structs side by side. Release with `using` or `free` |
| `alloc(u32, n)` | `n` numbers in a real `Uint32Array` (`u64` gives a `BigUint64Array`) |
| `arena(size)` | Memory for many allocations that are released together: `a.alloc(Slot, n)` |
| `free(x)` | Releases a struct, an array or an arena |
| `addressOf(x)` | The address of a struct or an array, as a `u64` |
| `fromAddress(Slot, at)` | The struct at an address |
| `fromAddress(u32, at, n)` | `n` numbers at an address, sharing the same memory |
| `thread(run, job)` | Starts `run(job)` on a new thread and returns the `Thread` |
| `join(t)` | Waits until the thread `t` has returned. A thread is joined once |
| `crc32c(crc, bytes, from, to)` | The CRC-32C of `bytes[from]` up to and without `bytes[to]`. `crc` is 0, or the CRC of the bytes before |

A struct is an ordinary class whose constructor takes no arguments.

Memory is kept as declared in Perry's native files, those that start with
`"use native"`. There:

- Arrays, arenas and references to structs are plain addresses, and nothing is
  checked: an index must be inside its array, and nothing may be used after it
  was freed.
- Regular code can call a native function with a typed array, which stays its
  own. It cannot hold an array of structs, an arena or an array made by native
  code; keep those in a field of a class of the native file and pass the object.
- `perry compile --native-debug` checks all of this while the program runs, and
  names the line of each mistake and of all memory that was never freed.
- `thread(run, job)` starts a real thread. `run` is a function of a native file
  that takes one object and returns nothing. All threads share all memory, and
  only `Atomics` makes an access safe that another thread can make at the same
  time. `--native-debug` checks every thread, and names each thread that was
  never joined or is joined twice.
- `perry compile --native-sanitize thread` reports two threads that use the same
  memory with nothing that orders them, and `--native-sanitize address` memory
  that is used after `free` or outside of what was allocated.

- `crc32c` is the instruction of the processor, 8 bytes at a time, where the
  processor the program is compiled for has it. That is the case by default on
  x86-64 and on Macs with Apple silicon, and with a `--march` such as
  `neoverse-n1` on other 64-bit ARM systems. Elsewhere it is a table, with the
  same result. The range must be inside the array; `--native-debug` checks it,
  and in Node.js, Bun and regular files a wrong one throws a `RangeError`.

## Functions of C

In a native file, `declare function` with the name and the types of a C function
is that function, and a call of it is a direct call. Node.js and Bun have no
such function, so a file that declares one runs only in Perry.

`@perryts/native/c` has the declarations of `open`, `creat`, `close`, `read`,
`write`, `pread`, `pwrite`, `fsync`, `fdatasync`, `fcntl`, `ftruncate`, `unlink`
and `rename`, the function `errno()`, and the flags of `open` (`O_CREAT` and the
others) and `F_FULLFSYNC` with the numbers of the system. It is for Linux,
Android and Apple's systems, not for Windows. In Node.js and Bun the
same names do the same thing with `node:fs`, so a file that imports them gives
the same results in all three:

```ts
"use native"
import { alloc, u8, type u32 } from "@perryts/native"
import { close, creat, open, pread, pwrite } from "@perryts/native/c"

export function roundTrip(path: Uint8Array): u32 {
  using bytes = alloc(u8, 4)
  bytes[0] = 200
  const fd = creat(path, 0o644)
  pwrite(fd, bytes, 4n, 0n)
  close(fd)
  bytes[0] = 0
  const again = open(path, 0, 0)
  pread(again, bytes, 4n, 0n)
  close(again)
  return bytes[0]
}
```

A path is its bytes in a `Uint8Array` with a 0 byte after them. An array goes
to C as its address, and the length is the argument beside it. A function that
fails returns -1, and `errno()`, read right after it, says why. `F_FULLFSYNC` is for
`fcntl` on Apple's systems, where `fsync` does not wait for the disk itself;
elsewhere it is -1, which `fcntl` refuses. In Node.js and Bun `fcntl` knows no
other command. Nothing compares a declaration with the C function it names.

## Numbers

| Type | Value |
| --- | --- |
| `u8`, `u16`, `u32`, `i8`, `i16`, `i32` | a `number` promised to fit |
| `u64`, `i64` | a `bigint` promised to fit |
| `f32`, `f64` | a `number`; a plain `number` field is an `f64` |

Each name is also a checked conversion: `u32(x)` takes a `number` or a `bigint`
and throws a `RangeError` when the value does not fit. `f32(x)` rounds to 32 bits;
`f32` and `f64` reject NaN and infinity. Plain arithmetic is not
checked, so write wrapping out: `(a + b) >>> 0`, `BigInt.asUintN(64, a + b)`.

## With a garbage collector

In Node.js and Bun, structs are normal objects and the garbage collector cleans
them up. There:

- `free` releases no memory itself. It ends the addresses given out for `x`.
- Addresses are stand-ins: unique, aligned to 8 bytes, and stable. An object
  whose address was taken stays alive until `free`.
- Offsets work inside arrays of numbers, but not between structs, because
  JavaScript does not know how many bytes a struct takes. For the same reason,
  only numbers count towards the size of an arena.

Threads run one after another there, and in Perry's regular files: `thread`
calls `run(job)` and returns when it is done, and `join` only checks that a
thread is joined once. So a program whose result depends on which thread runs
first, or in which one thread waits for another, does not run there.

`using` needs Node.js 24 or later, Bun, or a compiler that translates it.

## Tests

`npm run build`, then `npm run test:node`, `test:bun` or `test:perry`. The suite
is a plain program that prints the same text in all three.
