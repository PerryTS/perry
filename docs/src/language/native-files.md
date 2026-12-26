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
- Functions and classes of other native files.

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
  memory at the same time.
- Windows has no threads in native files yet.

## Native objects in regular files

A regular file can keep an object of a native class, compare it, and pass it back
to native functions. Its fields and methods are for native files only.

## Libraries for other languages

Native files can be compiled to a library with a C header, which C, Python, Go
and Rust call without Perry's runtime. See [C Libraries](c-libraries.md).

## Systems

Native files work on 64-bit ARM and x86 systems. For WebAssembly and 32-bit
systems Perry compiles them as regular TypeScript and says so.
