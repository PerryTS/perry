import { spawn } from "node:child_process";
import readline from "node:readline";

// What write() types is the start of the line: the rest that arrives on stdin
// completes it, and the end of stdin ends it.
const mode = process.env.READLINE_WRITE_CHILD;
if (mode) {
  const rl = readline.createInterface({
    input: process.stdin,
    output: process.stdout,
    terminal: mode === "terminal",
  });
  rl.on("line", (line) => process.stderr.write(`line ${JSON.stringify(line)}\n`));
  rl.question("", (answer) => {
    process.stderr.write(`answer ${JSON.stringify(answer)}\n`);
    rl.write("left");
  });
  rl.write("Bob");
  process.stderr.write("written\n");
} else {
  const args = process.argv[1]?.endsWith(".ts")
    ? ["--experimental-strip-types", "--no-warnings", process.argv[1]]
    : [];
  for (const kind of ["terminal", "plain"]) {
    const child = spawn(process.execPath, args, {
      env: { ...process.env, READLINE_WRITE_CHILD: kind },
      stdio: ["pipe", "ignore", "pipe"],
    });
    let text = "";
    child.stderr!.on("data", (chunk) => {
      const started = text !== "";
      text += chunk;
      if (!started) child.stdin!.write(" Smith\n");
      else if (text.includes("answer")) child.stdin!.end();
    });
    await new Promise<void>((done) => child.on("close", () => done()));
    console.log(kind, text);
  }
}
