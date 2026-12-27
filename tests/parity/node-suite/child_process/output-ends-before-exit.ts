import * as cp from "node:child_process";

// The output of a child that is over has ended when 'exit' comes, for the first
// child of a program too. An immediate of a 'data' listener still runs first.
const run = (args: string[], immediate: boolean) =>
  new Promise<string>((done) => {
    const seen: string[] = [];
    let text = "";
    let atExit = -1;
    const child = cp.spawn("/bin/sh", args);
    child.stdout.on("data", (chunk) => {
      text += chunk;
      if (!seen.includes("data")) {
        seen.push("data");
        if (immediate) setImmediate(() => seen.push("immediate"));
      }
    });
    child.stdout.on("end", () => seen.push("end"));
    child.on("exit", () => {
      seen.push("exit");
      atExit = text.length;
    });
    child.on("close", () => done(`${seen.join(" ")} ${atExit} of ${text.length}`));
  });

console.log("first", await run(["-c", "echo hello"], false));
for (let i = 0; i < 5; i++) console.log(i, await run(["-c", "echo hello"], false));
console.log("more", await run(["-c", "head -c 40000 /dev/zero"], false));
console.log("immediate", await run(["-c", "echo hello; sleep 0.05"], true));
