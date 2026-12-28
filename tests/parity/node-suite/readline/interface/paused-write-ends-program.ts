import { spawn } from "node:child_process";
import readline from "node:readline";

// A paused interface does not wait for stdin, also when `write()` began a
// line: the program ends by itself, and nobody hears the unfinished line.
if (process.env.PAUSED_WRITE_CHILD) {
  const rl = readline.createInterface({ input: process.stdin });
  rl.on("line", (line) => console.log("line", line));
  rl.write("abc");
  rl.pause();
  console.log("paused");
} else {
  const args = process.argv[1]?.endsWith(".ts")
    ? ["--experimental-strip-types", "--no-warnings", process.argv[1]]
    : [];
  const child = spawn(process.execPath, args, {
    env: { ...process.env, PAUSED_WRITE_CHILD: "1" },
    stdio: ["pipe", "pipe", "inherit"],
  });
  let output = "";
  child.stdout!.on("data", (chunk) => (output += chunk));
  // stdin stays open for as long as the child has to end by itself.
  let ended = "by itself";
  const timer = setTimeout(() => {
    ended = "after stdin";
    child.stdin!.end();
  }, 5000);
  child.on("close", (code) => {
    clearTimeout(timer);
    console.log(ended, code, JSON.stringify(output));
  });
}
