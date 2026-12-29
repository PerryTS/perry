# Memory: `perry/gc` and `transfer`

Perry frees memory on its own. Two tools help a program that must choose the moment: a game that
wants no pause inside a frame, or a program that works with large binary buffers.

## Collect between frames

```typescript,no-test
import { collect, minor, idleHint } from "perry/gc";

function frame() {
  update();
  render();
  idleHint(); // a pause, if one is due, happens here and not inside update()
  requestFrame(frame);
}
```

| Function | What it does |
|---|---|
| `idleHint()` | Collects only if a collection is due anyway. Returns whether it did. Cheap when nothing is due |
| `minor()` | Collects the young objects now. Returns the number of bytes freed |
| `collect()` | Collects everything now, like `gc()` |

`perry/gc` does not exist in Node.js or Bun.

## Give a buffer back {#transfer}

`ArrayBuffer.prototype.transfer(newLength?)` moves the contents to a new buffer and **detaches** the
old one. The old one then has length 0 and `detached` is `true`; using it throws a `TypeError`. This
is standard JavaScript.

```typescript,no-test
let scratch = new ArrayBuffer(64 * 1024 * 1024);
// ... use it ...
scratch = scratch.transfer(0); // the 64 MB are free now
```

- With the same length, the bytes are usually not copied. Another length copies what fits and fills
  the rest with zeros.
- `transferToFixedLength()` does the same and gives a buffer that cannot change its length.
- The buffer of a `WebAssembly.Memory` cannot be moved: `transfer()` throws a `TypeError`, and
  `postMessage` and `structuredClone` throw a `DataCloneError`. Copy it with
  `memory.buffer.slice()`.

A buffer that can grow, `new ArrayBuffer(length, { maxByteLength })`, reserves only addresses for
the maximum. Memory is used as it grows, and shrinking it by 64 KiB or more gives memory back to the
system.

There is no `free(value)`. Drop the last reference to an object, and the next collection frees it.
