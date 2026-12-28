# C Libraries

Perry can compile [native files](native-files.md) to a library that C, Python,
Go, Rust and every other language with a C interface can call. The library does
not contain Perry's runtime or a garbage collector. It needs only the C library
of the system, and it comes with a header.

```typescript,no-test
"use native"
import { free, type i32, type u32 } from "@perryts/native"

export const LIMIT = 64

class Item { value: i32 = 0; next: Item | null = null }
class Stack { top: Item | null = null; size: u32 = 0 }

export function addU32(a: u32, b: u32): u32 { return (a + b) >>> 0 }

export function stackNew(): Stack { return new Stack() }
export function stackPush(stack: Stack, value: i32): void {
  const item = new Item()
  item.value = value
  item.next = stack.top
  stack.top = item
  stack.size++
}
export function stackPop(stack: Stack): i32 {
  const item = stack.top
  if (item === null) return 0
  const value = item.value
  stack.top = item.next
  stack.size--
  free(item)
  return value
}
export function stackFree(stack: Stack): void {
  while (stack.top !== null) stackPop(stack)
  free(stack)
}

export function fillSquares(out: Uint32Array, from: u32): void {
  for (let i = 0; i < out.length; i++) out[i] = Math.imul(from + i, from + i) >>> 0
}
```

The examples on this page use this file as `calc.ts`. It is still TypeScript:
Node.js and Bun run it and give the same results.

## Building

```bash
perry compile calc.ts --output-type cdylib      # libcalc.so or libcalc.dylib, and calc.h
perry compile calc.ts --output-type cstaticlib  # libcalc.a, and calc.h
```

`cdylib` makes a shared library and `cstaticlib` a static one. Both hold the same
code and get the same header. A program that links the static library needs
nothing else but the C library.

On Linux the shared library has the soname `libcalc.so`. On macOS its install
name is `@rpath/libcalc.dylib`, so the program that links it says where it is
with `-Wl,-rpath,<folder>`.

The library is small because nothing comes with it. On Linux x86-64 the file
above gives a shared library of 15,032 bytes and a static one of 3,094 bytes.

## What is exported

The library exports the functions that the entry file exports, under exactly the
names they have there. Exported number and boolean constants are `#define` lines
in the header. Nothing else is visible: functions that are not exported, and
everything in the other files of the program, can be inlined or left out.

Two things follow from the names being the C names:

- An exported name that C cannot use is a compile error: a keyword of C or C++,
  a function of the C library such as `malloc`, a name that starts with `perry_`.
- An exported `let` is a compile error. Export a function that reads it.

## Types

| TypeScript | C |
| --- | --- |
| `u8`, `u16`, `u32` | `uint8_t`, `uint16_t`, `uint32_t` |
| `i8`, `i16`, `i32` | `int8_t`, `int16_t`, `int32_t` |
| `u64`, `i64` | `uint64_t`, `int64_t` |
| `number`, `f64` | `double` |
| `f32` | `float` |
| `boolean` | `bool` |
| `Item`, `Item \| null` | `struct Item *` |
| `Uint32Array` parameter `a` | `uint32_t *a, uint32_t a_length` |
| `Structs<Point>` parameter `p` | `struct Point *p, uint32_t p_length` |
| a `Uint32Array` field | `struct perry_array_u32`: `uint32_t *data`, then `uint32_t length` |
| `Arena` | `struct perry_arena *`, contents not shown |
| `Thread` | `struct perry_thread *`, contents not shown |
| `export const LIMIT = 64` | `#define LIMIT 64` |
| no result | `void` |

The other typed arrays work like `Uint32Array`, each with its own element type.
There are no strings in native files: a caller passes text as bytes, in a
`Uint8Array`.

## The header

Perry writes `calc.h` beside the library. For the file above it is:

```c
/* Made by Perry. Do not edit. */
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

struct Item;
struct Stack;

struct Item {
    int32_t value;
    struct Item *next;
};

struct Stack {
    struct Item *top;
    uint32_t size;
};

#define LIMIT 64

uint32_t addU32(uint32_t a, uint32_t b);
struct Stack *stackNew(void);
void stackPush(struct Stack *stack, int32_t value);
int32_t stackPop(struct Stack *stack);
void stackFree(struct Stack *stack);
void fillSquares(uint32_t *out, uint32_t out_length, uint32_t from);

#ifdef __cplusplus
}
#endif

/* Where Perry puts every field. A compiler that puts one elsewhere stops here. */
#ifdef __cplusplus
#define PERRY_LAYOUT(what) static_assert(what, #what)
#else
#define PERRY_LAYOUT(what) _Static_assert(what, #what)
#endif
PERRY_LAYOUT(sizeof(struct Item) == 16);
PERRY_LAYOUT(offsetof(struct Item, value) == 0);
PERRY_LAYOUT(offsetof(struct Item, next) == 8);
PERRY_LAYOUT(sizeof(struct Stack) == 16);
PERRY_LAYOUT(offsetof(struct Stack, top) == 0);
PERRY_LAYOUT(offsetof(struct Stack, size) == 8);
#undef PERRY_LAYOUT
```

It works in C and C++. Every class that an exported function can reach is a
struct with its fields in order, so C code reads and writes fields directly.
Methods are not in the header.

The lines at the end check that the C compiler puts every field where Perry puts
it. A compiler that lays a struct out differently refuses the header instead of
reading the wrong bytes.

Other languages do not read the header. There you write the structs again, as
the Python and Rust examples below do, and the numbers in these checks tell you
what they must be.

## Who frees what

- **Objects of the library** are created and freed by exported functions of the
  library, such as `stackNew` and `stackFree` above. Do not call C's `free` on
  them, and do not create them with `malloc`: a library built with
  `--native-debug` keeps its memory elsewhere, and an arena is not one block.
- **Arrays that the caller passes** belong to the caller. The library uses them
  during the call. It must not free them, and it should not keep them unless
  both sides agree on it.
- **A function cannot return an array.** If the caller knows the size, it passes
  the array to fill, as `fillSquares` does. If only the library knows the size,
  return an object that has the array as a field, and export a function that
  frees it.

## Calling C from the library

A native file of the library can call functions of C that it declares, see
[Calling C](native-files.md#calling-c). The library then needs these functions
where it is loaded or linked. Those of the C library of the system are always
there. A shared library is linked with nothing else, so a function of another
library fails the link. An archive leaves the name open, and the program that
links the archive links the other library too.

## Nothing is checked

As in every native file, the library does not check its arguments. A wrong
length, a pointer to freed memory or a `NULL` where an object is expected are
mistakes of the caller, as with a library written in C.

`--native-debug` works for libraries too. Such a library stops at the first
mistake inside it and names the line of the TypeScript file. Use it while you
develop, not for the library you ship. A debug library must stay loaded until the
program ends.

## Threads

Loading the library runs no code, and the library has no lock, no thread and no
state that your TypeScript does not create. So any number of threads can call it
at the same time as long as they work on different objects and arrays.

A top-level `let` of a native file is one piece of memory for all threads, like a
global variable in C, and so is an object that two threads share. The library
does not protect them: the caller uses a lock, or the library uses `Atomics`. A
`const` is always safe.

A library can start [threads](native-files.md#threads) of its own. Do not unload
a library whose threads still run. A program that links the static library on
Linux links with `-pthread` if the library has threads.

## Which processors

On x86-64 the library needs a processor with AVX2 (the level `x86-64-v3`)
unless you say otherwise. It does not check: on an older processor the program
stops with an illegal instruction.
[`--march`](../cli/flags.md) changes this, for example `--march x86-64` for
every 64-bit x86 processor. On Apple silicon the code is for the M1 and later.

## Calling the library

Each program below prints

```text
42
9 1
4096
```

and so does Node.js when it calls the same functions of `calc.ts`.

### C

```c
#include "calc.h"
#include <stdio.h>

int main(void) {
  printf("%u\n", addU32(40, 2));

  struct Stack *stack = stackNew();
  stackPush(stack, 7);
  stackPush(stack, 9);
  int32_t top = stackPop(stack);
  printf("%d %u\n", top, stack->size);
  stackFree(stack);

  uint32_t squares[LIMIT];
  fillSquares(squares, LIMIT, 1);
  printf("%u\n", squares[LIMIT - 1]);
  return 0;
}
```

```bash
cc main.c -L. -lcalc -Wl,-rpath,"$PWD" -o main    # shared
cc main.c libcalc.a -o main                       # static
```

### Python

`ctypes` needs the types of every function, and the structs written again.

```python
import ctypes
import sys
from ctypes import POINTER, Structure, c_int32, c_uint32

class Item(Structure):
    pass

Item._fields_ = [("value", c_int32), ("next", POINTER(Item))]

class Stack(Structure):
    _fields_ = [("top", POINTER(Item)), ("size", c_uint32)]

calc = ctypes.CDLL(sys.argv[1])  # the path of libcalc.so or libcalc.dylib
calc.addU32.argtypes, calc.addU32.restype = [c_uint32, c_uint32], c_uint32
calc.stackNew.argtypes, calc.stackNew.restype = [], POINTER(Stack)
calc.stackPush.argtypes, calc.stackPush.restype = [POINTER(Stack), c_int32], None
calc.stackPop.argtypes, calc.stackPop.restype = [POINTER(Stack)], c_int32
calc.stackFree.argtypes, calc.stackFree.restype = [POINTER(Stack)], None
calc.fillSquares.argtypes = [POINTER(c_uint32), c_uint32, c_uint32]
calc.fillSquares.restype = None

print(calc.addU32(40, 2))

stack = calc.stackNew()
calc.stackPush(stack, 7)
calc.stackPush(stack, 9)
top = calc.stackPop(stack)
print(top, stack.contents.size)
calc.stackFree(stack)

squares = (c_uint32 * 64)()
calc.fillSquares(squares, 64, 1)
print(squares[63])
```

```bash
python3 main.py ./libcalc.so
```

### Go

cgo reads the header, so structs, constants and functions come from it.

```go
package main

// #cgo CFLAGS: -I.
// #cgo LDFLAGS: -L. -lcalc
// #include "calc.h"
import "C"

import "fmt"

func main() {
	fmt.Println(C.addU32(40, 2))

	stack := C.stackNew()
	C.stackPush(stack, 7)
	C.stackPush(stack, 9)
	top := C.stackPop(stack)
	fmt.Println(top, stack.size)
	C.stackFree(stack)

	var squares [C.LIMIT]C.uint32_t
	C.fillSquares(&squares[0], C.LIMIT, 1)
	fmt.Println(squares[C.LIMIT-1])
}
```

```bash
CGO_LDFLAGS="-Wl,-rpath,$PWD" go build -o main main.go    # shared
go build -o main main.go                                  # static: only libcalc.a is in the folder
```

### Rust

```rust
#[repr(C)]
struct Item {
    value: i32,
    next: *mut Item,
}

#[repr(C)]
struct Stack {
    top: *mut Item,
    size: u32,
}

const LIMIT: usize = 64;

#[allow(non_snake_case)]
extern "C" {
    fn addU32(a: u32, b: u32) -> u32;
    fn stackNew() -> *mut Stack;
    fn stackPush(stack: *mut Stack, value: i32);
    fn stackPop(stack: *mut Stack) -> i32;
    fn stackFree(stack: *mut Stack);
    fn fillSquares(out: *mut u32, out_length: u32, from: u32);
}

fn main() {
    unsafe {
        println!("{}", addU32(40, 2));

        let stack = stackNew();
        stackPush(stack, 7);
        stackPush(stack, 9);
        let top = stackPop(stack);
        println!("{} {}", top, (*stack).size);
        stackFree(stack);

        let mut squares = [0u32; LIMIT];
        fillSquares(squares.as_mut_ptr(), LIMIT as u32, 1);
        println!("{}", squares[LIMIT - 1]);
    }
}
```

```bash
rustc -O main.rs -L . -l calc -C link-arg=-Wl,-rpath,"$PWD"    # shared
rustc -O main.rs -L . -l static=calc                           # static
```

## What a call costs

A call into the library costs what a call into the same library written in C
costs. There is no entry code, no check and no conversion: an exported function
is the function.

We measured it on Linux x86-64 with 27 functions, one for every row of the
table of types, written in TypeScript and again in C
([`benchmarks/gates/native-call-cost`](https://github.com/PerryTS/perry/tree/main/benchmarks/gates/native-call-cost)).
Against clang 23 with `-O2 -march=x86-64-v3 -ffp-contract=off`:

- All 27 functions have the same instructions as the C ones, in the shared and
  in the static library.
- Through the shared library, a call of a function with two or three
  instructions took 3.5 to 3.9 ns on both sides, and the ratio of Perry's time
  to C's was 1.000 or 1.001 for every function.
- Linked statically, such a call took 1.8 to 2.8 ns on both sides. The ratio was
  between 0.992 and 1.001 for 26 functions and 1.057 for one, a sum of 8
  numbers that the linker had put at another address; the same C code moved by
  the same amount shows the same difference.

`-ffp-contract=off` makes C compute `a * b + c` as TypeScript does, with two
roundings. Without `-march=x86-64-v3` the C compiler may not use AVX2, and
Perry's loops over arrays were up to 1.8 times as fast as C's.

On macOS with Apple silicon (an M1 with nothing else running, clang 23 with
`-O2 -ffp-contract=off`), 25 of the 27 functions have the same instructions, and
the other two have the same number of instructions. A call takes between 0.998
and 1.002 times what the C library takes. Perry keeps the frame pointer where
clang does, on 64-bit ARM in every function that calls another, so a profiler
shows a function of the library under its caller, as it shows a C function.
Call cost has not been measured on Linux with ARM processors yet.

## What is refused

- **Regular files.** Every file of the program must start with `"use native"`.
  A library with a regular file in it would need the runtime, so the compiler
  stops and names the file. Imports of types only are fine.
- **An array as a result**, as described above.
- **Windows.** `--target windows` is refused for now.
- WebAssembly and 32-bit systems, which have no native mode.

## Systems

C libraries are for macOS and Linux on 64-bit ARM and x86. Callers in C, Python,
Go and Rust are tested on Linux x86-64 and on macOS with Apple silicon, on one
thread and on 16 threads at once. A library can be built for Linux on ARM, but
it has not been run there. The examples on this page were run on Linux x86-64.

Windows is not supported yet and not tested.
