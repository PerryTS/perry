// A `once` stdin listener fires for the first chunk only, and
// `prependListener` / `prependOnceListener` put a listener ahead of the ones
// already registered: through an alias after a literal `process.stdin.on`
// (readline owns the listeners), and with only literal and aliased calls
// that leave the listeners to the runtime.
//
// The parity runner gives a case no stdin, so this re-spawns itself with a
// pipe on the child's stdin and writes two chunks with a pause between them.
import { spawn } from "node:child_process";

const ROLE_ENV = "PERRY_STDIN_ONCE_PREPEND_ROLE";
const role = process.env[ROLE_ENV] ?? "";
const text = (c: unknown) => String(c).trim();

if (role === "alias-once") {
  process.stdin.on("end", () => console.log("END"));
  const stream = process.stdin;
  stream.once("data", (c) => console.log("ONCE " + text(c)));
  stream.on("data", (c) => console.log("ON " + text(c)));
} else if (role === "prepend") {
  process.stdin.on("end", () => console.log("END"));
  const stream = process.stdin;
  stream.on("data", (c) => console.log("A " + text(c)));
  stream.prependListener("data", (c) => console.log("B " + text(c)));
  stream.prependOnceListener("data", (c) => console.log("C " + text(c)));
} else if (role === "literal-once") {
  const stream = process.stdin;
  stream.on("end", () => console.log("END"));
  process.stdin.once("data", (c) => console.log("ONCE " + text(c)));
  stream.on("data", (c) => console.log("ON " + text(c)));
} else {
  const childArgs = [...process.execArgv, ...process.argv.slice(1)];
  const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
  const runRole = (name: string) =>
    new Promise<void>((resolve) => {
      const child = spawn(process.execPath, childArgs, {
        env: { ...process.env, [ROLE_ENV]: name },
        stdio: ["pipe", "inherit", "inherit"],
      });
      child.on("exit", (code) => {
        console.log(name + " exit:", code);
        resolve();
      });
      (async () => {
        child.stdin!.write("first\n");
        await pause(300);
        child.stdin!.write("second\n");
        await pause(300);
        child.stdin!.end();
      })();
    });

  (async () => {
    await runRole("alias-once");
    await runRole("prepend");
    await runRole("literal-once");
    console.log("done");
  })();
}
