# Threads

`perry/thread` runs your functions on other processor cores. Use it for heavy calculations: to
process a big list faster, or to keep a window responsive meanwhile. For waiting on files or the
network you do not need it; `await` does that.

```typescript
{{#include ../../examples/runtime/thread_snippets.ts:overview-header}}
```

| Function | What it does |
|---|---|
| `parallelMap(list, fn)` | Like `list.map(fn)`, on all cores. Returns the results in the same order. |
| `parallelFilter(list, test)` | Like `list.filter(test)`, on all cores. |
| `spawn(fn)` | Runs `fn` once on a new thread and returns a promise of its result. |

`parallelMap` and `parallelFilter` wait until everything is done. `spawn` returns at once, and your
program goes on:

```typescript
{{#include ../../examples/runtime/thread_snippets.ts:spawn-non-blocking}}
```

Several threads at the same time:

```typescript
{{#include ../../examples/runtime/thread_snippets.ts:spawn-multiple}}
```

In a window, start the work with `spawn` and show the result when it comes:

```typescript
{{#include ../../examples/ui/threading/snippets.ts:ui-keep-responsive}}
```

If the function throws, `parallelMap` and `parallelFilter` throw the error, and the promise of
`spawn` rejects.

## Values are copied

Each thread has its own memory. What a function uses from outside, and what it returns, is copied:

```typescript
{{#include ../../examples/runtime/thread_snippets.ts:spawn-capture}}
```

Copying a number costs almost nothing; copying strings, lists and objects takes longer the bigger
they are. So a thread pays off when the work for each element is much heavier than copying it. For a
short calculation, `map` and `filter` are faster. A list with fewer elements than cores is processed
without threads.

## What a thread may not do {#no-shared-mutable-state}

**Change a variable from outside.** The compiler refuses it:

```text
let total = 0;
parallelMap(data, (item) => {
  total += item;      // the build stops
  return item;
});
```

Return values and combine them afterwards:

```typescript
{{#include ../../examples/runtime/thread_snippets.ts:overview-reduce-instead}}
```

**Use an object, list or class instance of the file level.** Variables outside every function belong
to the main thread. Numbers, booleans and strings that never change can be read, and functions
declared with `function` can be called. For the rest, copy it into a variable inside a function
first, or pass it as a value:

```typescript,no-test
const table = { rate: 0.2 };          // file level

function run(prices: number[]) {
  const copy = table;                 // now it can be copied to the threads
  return parallelMap(prices, (price) => price * copy.rate);
}
```

Both rules also hold for the functions that the thread calls. The error names the variable and the
line. Where the compiler cannot tell which function that is, such as a callback or a method with a
computed name, the access throws a `TypeError` in the thread. The variables that a class declared
inside a function uses are copied like the function's own, and so are its static fields. A class with
a computed member name cannot be sent when it uses variables of the function or is made more than
once, and a thread cannot return a class of that kind: both are a `TypeError`. So is sending one
whose methods, accessors or prototype the program changed after its declaration, and one with a
static member whose name is computed or a symbol. A copy does not run getters: a property with a
getter is `undefined` in it.

**Be given by its name.** Write the function in place, `spawn(() => work(1))` and not
`spawn(work)`, so that the compiler can check it.

**Wait.** The function cannot be `async`, use `await`, or start other threads. Do that on the main
thread.

**Use an open file.** File descriptors and `FileHandle` objects do not work in another thread
(`EBADF`). Pass the path and open the file there.

## Shared memory

Only a `SharedArrayBuffer` is shared and not copied. Use `Atomics` to coordinate the threads, and
create the typed array inside each one instead of passing it:

```typescript,no-test
const memory = new SharedArrayBuffer(4);
await spawn(() => Atomics.add(new Int32Array(memory), 0, 1));
console.log(new Int32Array(memory)[0]);   // 1
```

## Workers of Node.js

Existing programs that use `node:worker_threads` or the global `Worker` work too, see
[Workers](../stdlib/worker-threads.md).
