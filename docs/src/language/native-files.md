# Native files

A TypeScript file that starts with `"use native"` is compiled to machine code
that never calls Perry's runtime or its garbage collector. It is as fast as the
same program in C, and it is still TypeScript: the file gives the same results in
Node.js and Bun.

```typescript
"use native"
import { type u8, type u32 } from "@perryts/native"

export function checksum(bytes: Uint8Array): u32 {
  let sum: u32 = 0
  for (const byte of bytes) sum = (sum * 31 + byte) >>> 0
  return sum
}
```

Regular files import and call `checksum` like any other function.

## What a native file can use

- Numbers, booleans and `bigint` values of at most 64 bits. A parameter, a result
  and a field have a declared type: `number`, `boolean`, or one of the number
  types of [`@perryts/native`](https://github.com/PerryTS/perry/tree/main/packages/perry-native).
- Classes with fields and methods. An object lives until `free(object)` or the
  end of its `using` block, not until a garbage collector finds it.
- `alloc(Class, n)` and `alloc(u32, n)` for arrays without gaps, `arena(size)` for
  memory that is released together, `addressOf` and `fromAddress`.
- Typed arrays of the caller, for as long as the call takes.
- `Atomics.load`, `store`, `add`, `sub`, `and`, `or`, `xor`, `exchange` and
  `compareExchange` on arrays of integers. Each is one instruction that other
  threads see as a whole, as the `atomic_*` functions of C are.
- `thread` and `join`, see [Threads](#threads).
- `crc32c`, see [Checksums](#checksums).
- Functions and classes of other native files.
- Functions of C, see [Calling C](#calling-c).
- `__platform__`, see [One file for several systems](#one-file-for-several-systems).

Strings, closures, regular arrays and objects, inheritance, generics, `throw` and
`async` are compile errors for now, and so is a call of a regular function.

## Nothing is checked

An index outside of an array, a use after `free` and a `null` used as an object
are mistakes of the program, as in C: it may crash or compute nonsense. The types
are promises too. A value that does not fit its declared type gives a wrong result.

Compile with [`--native-debug`](../cli/flags.md) to find such mistakes. The program
then stops at the first one and names its line, and at its end it lists all memory
that was never freed.

## Threads

`thread(run, job)` starts `run(job)` on a new thread and returns a `Thread`.
`join(t)` waits until that thread has returned.

```typescript
"use native"
import { alloc, free, join, thread, type Thread, u32 } from "@perryts/native"

class Job {
  counter: Uint32Array | null = null
  times: u32 = 0
  worker: Thread | null = null
}

function count(job: Job): void {
  const counter = job.counter
  if (counter === null) return
  for (let i = 0; i < job.times; i++) Atomics.add(counter, 0, 1)
}

export function countOn(threads: u32, times: u32): u32 {
  const counter = alloc(u32, 1)
  const jobs = alloc(Job, threads)
  for (const job of jobs) {
    job.counter = counter
    job.times = times
    job.worker = thread(count, job)
  }
  for (const job of jobs) {
    if (job.worker !== null) join(job.worker)
  }
  const total = counter[0]
  free(jobs)
  free(counter)
  return total
}
```

- `run` is the name of a function of a native file. It takes one object of a
  native class and returns nothing. What the thread needs and what it finds are
  fields of that object.
- All threads share all native memory, and nothing protects it. Memory that one
  thread writes while another uses it is safe only through `Atomics`. Anything
  else gives wrong values, as in C.
- The starter joins each thread once, and frees the job and its memory only
  after `join`.
- The program stops if the system cannot start a thread.
- In Node.js and Bun, and in regular files, threads run one after another:
  `thread` calls `run(job)` and returns when it is done. A program whose result
  depends on which thread runs first, or in which one thread waits for another,
  does not run there.
- With `--native-debug` the checks work on every thread, and the program also
  says where a thread started that was never joined, and stops at a `join` of a
  thread that was joined before. It does not find two threads that use the same
  memory at the same time; [`--native-sanitize thread`](#sanitizers) does.
- Windows has no threads in native files yet.

## Sanitizers

`perry compile --native-sanitize thread` and `--native-sanitize address` build the
native files with ThreadSanitizer or AddressSanitizer, the tools of LLVM that C
programs are checked with. The program runs as before, slower, and writes a
report when it makes a mistake.

- `thread` finds two threads that use the same memory, one of them writing, with
  nothing that orders them: no `join` in between and no `Atomics`. It finds this
  even in a run where the two did not meet, and the program ends with a failure
  after it has run.
- `address` finds memory that is used after `free`, freed twice, or read or
  written outside of what `alloc` or `new` gave. The program stops at the first
  one. An arena is one piece of memory to it: it finds a use after the arena
  was freed, and no index outside of an array inside the arena.
- `--native-debug` finds what `address` finds and names the line in your file. It
  also finds an index outside of an array inside an arena, a `null` used as an
  object, a value that does not fit its type, memory and threads that were left
  behind. It does not find two threads on the same memory; `thread` does.
- Only native code is watched. Regular code and Perry's runtime are not, so a
  typed array that regular code changes while a native thread uses it is not
  reported.
- A report names the native functions, as `perry_native_` followed by the file
  and the function, and not the line.
- On Linux `address` also lists the memory that native code never freed when
  the program ends, and the program then ends with a failure.
  `ASAN_OPTIONS=detect_leaks=0` turns that off.
- The flag is for programs on macOS and Linux, one sanitizer per build, and not
  together with `--native-debug`. Clang links the program, with the sanitizer
  libraries that come with it (compiler-rt); clang 23 is the one that is tested.

## Checksums

`crc32c(crc, bytes, from, to)` is the CRC-32C of `bytes[from]` up to and without
`bytes[to]`: the checksum of iSCSI, ext4 and many storage engines, and not the
CRC-32 of zip files and of `node:zlib`. Start with 0, or go on from the CRC of
the bytes before:

```typescript
"use native"
import { crc32c, type u32 } from "@perryts/native"

export function pageChecksum(header: Uint8Array, page: Uint8Array): u32 {
  const crc = crc32c(0, header, 0, header.length)
  return crc32c(crc, page, 0, page.length)
}
```

In a native file this is the CRC-32C instruction of the processor, 8 bytes at a
time, as a C program does it with `_mm_crc32_u64` or `__crc32cd`. The processor
that the program is compiled for must have the instruction:

| Compiled for | CRC-32C |
| --- | --- |
| x86-64 on Linux, macOS and Windows, Macs with Apple silicon | the instruction |
| 64-bit ARM on Linux, Android and iOS | a table, about 20 times slower |
| The same with a `--march` that has the instruction, such as `neoverse-n1` | the instruction |
| x86-64 with `--march x86-64` or `generic` | a table |

The result is the same everywhere. Perry chooses when it compiles, and the
program does not look at the processor it runs on. In Node.js, Bun and regular
files `crc32c` is a table in TypeScript.

## Calling C

`declare function` with the name and the types of a C function is that function.
A call of it is one call instruction, as in a C program:

```typescript,no-test
"use native"
import { alloc, type i32, type i64, type u32, type u64, u8 } from "@perryts/native"

declare function pwrite(fd: i32, bytes: Uint8Array, n: u64, at: i64): i64

export function writeZeros(fd: i32, n: u32): i64 {
  using zeros = alloc(u8, n)
  return pwrite(fd, zeros, BigInt(n), 0n)
}
```

- A number goes as it is: `i32` is C's `int`, `u64` is `size_t`, `i64` is
  `off_t` and `ssize_t`, `number` is `double`, `boolean` is `bool`.
- An array of numbers goes as the address of its first element, and nothing
  else. Where C wants the length, it is an argument that you write.
- An object of a native class goes as its address. C sees the struct that the
  [header of a library](c-libraries.md#the-header) shows for the class.
- `null` goes as `NULL`, for a parameter whose type ends in `| null`.
- The result is a number, a boolean or `void`. Declare a pointer that C returns
  as `u64`, and make an object or an array of it with `fromAddress`.
- A string, a function and a struct that C takes as a value have no form yet.
  A declaration with a string or a function is a compile error. A path is its
  bytes in a `Uint8Array` with a 0 byte after them.

`export declare function` lets other native files import the function.

**Nothing compares the declaration with the C function.** A wrong type or a
missing parameter is not noticed. The call then passes the wrong values, as it
does in a C program that declares a function by hand instead of including its
header.

The name must be a function of a library that the program links. The C library
of the system is always one. Another library is linked as for regular files,
with the [`perry.nativeLibrary`](../native-libraries/manifest-v1.md) entry of its
package. If no library has a function of that name, linking fails, and Perry
names the file and line of the declaration.

Some functions of the C library take more arguments than their C declaration
names, such as the `mode` of `open`. Some systems pass those in another way.
Perry knows these functions by name and calls them as C does: `open`, `openat`,
`fcntl`, `ioctl`, `printf`, `fprintf`, `dprintf`, `sprintf`, `snprintf`, `scanf`,
`sscanf`, `fscanf`, `syscall`, `prctl`, `mremap`, `sem_open`, `mq_open`, `execl`
and `execlp`. Declare such a function with the arguments that your calls pass,
such as `open(path: Uint8Array, flags: i32, mode: i32): i32`. Do not declare
another function of this kind with more arguments than C names: it would get
them wrong, on macOS with Apple silicon in every case.

With `--native-debug`, an array or an object is checked before the call, unless
the type of its parameter ends in `| null`: it must be memory that was not
freed. What the C function then reads and writes is not checked.

### File functions

`@perryts/native/c` has the declarations of some functions of the C library:
`open`, `creat`, `close`, `read`, `write`, `pread`, `pwrite`, `fsync`,
`fdatasync`, `fcntl`, `ftruncate`, `unlink` and `rename`, for Linux, Android and
Apple's systems, not for Windows. In Node.js and Bun the same names do the same thing
with `node:fs`, so a native file that imports them gives the same results in all
three.

```typescript,no-test
"use native"
import { alloc, u8, type u32 } from "@perryts/native"
import { close, creat, open, pread, pwrite } from "@perryts/native/c"

// Writes four bytes to the file `path` and reads them back.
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

A function that fails returns -1, as in C, and `errno()` gives the number of the
reason. Read it right after the call that failed: 2 means that there is no such
file and 28 that the disk is full, on Linux and macOS alike.

The flags of `open` have other numbers on each system. The module has them for
the system the program is compiled for: `O_RDONLY`, `O_WRONLY`, `O_RDWR`,
`O_CREAT`, `O_EXCL`, `O_TRUNC`, `O_APPEND`, `O_CLOEXEC`, `O_DSYNC` and `O_SYNC`.

```typescript,no-test
"use native"
import { type i32 } from "@perryts/native"
import { errno, F_FULLFSYNC, fcntl, fdatasync, O_CREAT, O_EXCL, O_RDWR, open } from "@perryts/native/c"

declare const __platform__: number

// A new file, or the reason with a minus.
export function create(path: Uint8Array): i32 {
  const fd = open(path, O_RDWR | O_CREAT | O_EXCL, 0o644)
  return fd < 0 ? -errno() : fd
}

// Waits until the disk has what was written.
export function sync(fd: i32): i32 {
  if (__platform__ === 0) return fcntl(fd, F_FULLFSYNC, 0)
  return fdatasync(fd)
}
```

On macOS `fsync` gives the data to the disk, which may keep it in its own memory
for a while. `fcntl(fd, F_FULLFSYNC, 0)` waits until it is stored. `F_FULLFSYNC`
is -1 on other systems, and `fcntl` then fails. `fdatasync` belongs to Linux and
Android; use the other two on macOS. In Node.js and Bun, `fcntl` knows only
`F_FULLFSYNC`.

### One file for several systems

`declare const __platform__: number` at the top level of a native file is the
[number of the system](../platforms/overview.md#platform-detection) that the
program is compiled for, as in regular files: 0 is macOS and 4 is Linux. Perry
knows it when it compiles. The side of an `if`, a `?:`, an `&&` or an `||` that
the number rules out is not compiled, so a C function that only one system has
can be called there. Top-level constants can use it too:

```typescript,no-test
"use native"
import { type i32 } from "@perryts/native"

declare const __platform__: number
const APPLE = __platform__ === 0

declare function clonefile(from: Uint8Array, to: Uint8Array, flags: i32): i32
declare function link(from: Uint8Array, to: Uint8Array): i32

export function copyOrLink(from: Uint8Array, to: Uint8Array): i32 {
  return APPLE ? clonefile(from, to, 0) : link(from, to)
}
```

Node.js and Bun do not have `__platform__`.

## Native objects in regular files

A regular file can keep an object of a native class, compare it, and pass it back
to native functions. Its fields and methods are for native files only.

## Libraries for other languages

Native files can be compiled to a library with a C header, which C, Python, Go
and Rust call without Perry's runtime. See [C Libraries](c-libraries.md).

## Systems

Native files work on 64-bit ARM and x86 systems. For WebAssembly and 32-bit
systems Perry compiles them as regular TypeScript and says so.
