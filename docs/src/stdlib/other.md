# Other modules

This page shows modules that have no page of their own: child processes, images, pseudo-terminals
and file watching.

## Child processes

`node:child_process` works as in Node.js:

```typescript,no-test
import { execFileSync, spawn } from "node:child_process";

console.log(execFileSync("git", ["status", "--short"], { encoding: "utf8" }));

const child = spawn("npm", ["test"], { stdio: "inherit" });
child.on("exit", (code) => console.log("code", code));
```

`fork` starts a program or a script with Node.js, so it needs one on the computer. For work inside
your own program, use [threads](../threading/overview.md).

Perry adds three functions for a process that goes on after your program ends and writes to a log
file. They do not exist in Node.js:

```typescript,no-test
{{#include ../../examples/stdlib/other/snippets.ts:child-process}}
```

## Images (`sharp`) {#sharp-image-processing}

Perry has its own version of `sharp`, with the common part of its functions:

```typescript,no-test
import sharp from "sharp";

await sharp("input.png").resize(300, 200).toFile("output.png");
const small = await sharp("input.jpg").resize(1600).jpeg({ quality: 80 }).toBuffer();
const upload = await sharp("input.jpg")
  .rotate()
  .resize({ width: 2400, height: 2400, fit: "inside", withoutEnlargement: true })
  .toBuffer();
```

It has `resize`, `extract`, `extend`, `trim`, `rotate`, `autoOrient`, `flip`, `flop`, `blur`, `sharpen`,
`grayscale`, `composite`, `metadata`, `jpeg`, `png`, `webp`, `avif`, `toBuffer` and `toFile`.
**Other functions of `sharp` are missing.**

The default export is the same function through `import`, `import()` and `require`. It has the members `kernel`,
`fit`, `gravity`, `position`, `strategy`, `versions`, `cache`, `concurrency`, `counters` and `simd`. The last four
keep and return their settings; Perry has no operation cache and works on each image on one thread.

`metadata()` tells about the input: `format`, `mediaType`, `size` (of a buffer), `width`, `height`, `space`,
`channels`, `depth`, `hasAlpha`, `orientation` (EXIF), `autoOrient` and, for GIF and animated WebP, `pages`.

`jpeg` also takes `chromaSubsampling`, `progressive` and `optimiseCoding`; as in the package, it stores one colour
sample for four pixels unless `chromaSubsampling` is `"4:4:4"`, and puts transparent pixels on black. Its other options
(`mozjpeg`, `trellisQuantisation`, …) have no effect.

A JPEG with four inks (CMYK) is shown by its own colour profile. Without one, Perry comes close to the colours of the
package, but not to the digit. A profile in any other image is not used.

`jpeg`, `webp` and `avif` take `quality`, and `toBuffer({ resolveWithObject: true })` gives `{ data, info }`.
**WebP output is always lossless**, so its `quality` does not make a file smaller; use `jpeg` or `avif` for that.

`resize` takes all options of the package. The crop strategies `entropy` and `attention` throw, and so does
a `background` as `rgb(…)` or by a colour name outside the 16 basic ones; write those as `#rrggbb` or `{ r, g, b, alpha }`. Steps run in the order
of the calls, where the package turns an image first and merges two `resize` calls: call `rotate()` before `resize()`.

The licence of the JPEG encoder asks for a credit: programs that use `sharp` must carry this sentence in their
documentation: "This software is based in part on the work of the Independent JPEG Group."

## Pseudo-terminals (`node-pty`)

Runs a program that expects a terminal, on macOS, Linux and Windows. The names `@lydell/node-pty` and
`bun-pty` give the same module.

```typescript,no-test
import { spawn } from "node-pty";

const terminal = spawn("bash", [], { name: "xterm-256color", cols: 80, rows: 24 });
const output = terminal.onData((data) => process.stdout.write(data));
terminal.onExit(({ exitCode }) => console.log("code", exitCode));

terminal.write("echo hello\n");
terminal.resize(120, 40);
output.dispose();          // stop listening
terminal.kill();           // SIGHUP, or the signal that you name
```

On other systems `spawn` throws an error.

## Watching files (`@parcel/watcher`)

```typescript,no-test
import watcher from "@parcel/watcher";

const subscription = await watcher.subscribe(process.cwd(), (error, events) => {
  for (const event of events) console.log(event.type, event.path);
}, { ignore: ["node_modules"] });

await subscription.unsubscribe();
```

Renaming a file gives a `delete` and a `create`. If you ask for a `backend` that is not there, the
usual one of the system is used.

## Packages from npm

Packages written in JavaScript are compiled as they are, see [npm packages](../packages/porting.md).
The [folder of comparisons](https://github.com/PerryTS/perry/tree/main/tests/parity/npm) names those
whose output is compared with Node.js in every nightly test, such as `zod`, `lodash`, `dayjs`,
`nodemailer`, `ws` and `uuid`.
