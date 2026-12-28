import * as cp from "node:child_process";

// A short-lived child can be reaped before or after EOF is delivered.
// Check the bytes visible at both events, including for the first child.
const run = (script: string, immediate = false) =>
  new Promise<string>((done) => {
    const seen: string[] = [];
    let text = "";
    let atExit = -1;
    let atEnd = -1;
    const child = cp.spawn("/bin/sh", ["-c", script]);
    child.stdout.on("data", (chunk) => {
      text += chunk;
      if (!seen.includes("data")) {
        seen.push("data");
        if (immediate) setImmediate(() => seen.push("immediate"));
      }
    });
    child.stdout.on("end", () => {
      seen.push("end");
      atEnd = text.length;
    });
    child.on("exit", () => {
      seen.push("exit");
      atExit = text.length;
    });
    child.on("close", () => {
      const events = immediate ? seen.join(" ") : seen[0] + " " + seen.length;
      done(`${events} end=${atEnd} exit=${atExit} total=${text.length}`);
    });
  });

console.log("first", await run("echo hello"));
for (let i = 0; i < 5; i++) console.log(i, await run("echo hello"));
console.log("more", await run("head -c 40000 /dev/zero"));
// Keep the pipe open for the immediate, then close it before the child exits.
console.log("immediate", await run("echo hello; sleep 0.05; exec 1>&-; sleep 0.05", true));
