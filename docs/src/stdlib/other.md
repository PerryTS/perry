# Other modules

This page shows modules that have no page of their own: child processes and
pseudo-terminals.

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

## Packages from npm

Packages written in JavaScript are compiled as they are, see [npm packages](../packages/porting.md).
`sharp`, `@parcel/watcher` and others bring [a native addon](../packages/native-addons.md).
The [folder of comparisons](https://github.com/PerryTS/perry/tree/main/tests/parity/npm) names those
whose output is compared with Node.js in every nightly test, such as `zod`, `lodash`, `dayjs`,
`nodemailer`, `ws` and `uuid`.
