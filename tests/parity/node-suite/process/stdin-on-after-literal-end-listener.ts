// A `data` listener added through the stdin OBJECT (a parameter here) after a
// literal `process.stdin.on("end")` still receives the input (#15621).
//
// The parity runner gives a case no stdin, so this re-spawns itself with a
// pipe on the child's stdin and runs the shape in a child role.
import { spawn } from "node:child_process";

const ROLE_ENV = "PERRY_15621_STDIN_ROLE";
const role = process.env[ROLE_ENV] ?? "";

function attach(stream: NodeJS.ReadableStream, tag: string) {
  stream.on("data", (c) => console.log(tag + " " + String(c).trim()));
}

if (role === "end-first") {
  process.stdin.on("end", () => console.log("END"));
  attach(process.stdin, "DATA");
} else if (role === "data-first") {
  attach(process.stdin, "DATA");
  process.stdin.on("end", () => console.log("END"));
} else {
  const childArgs = [...process.execArgv, ...process.argv.slice(1)];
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
      child.stdin!.write("hi\n");
      child.stdin!.end();
    });

  (async () => {
    await runRole("end-first");
    await runRole("data-first");
    console.log("done");
  })();
}
