import { spawn } from "node:child_process";

// process.stdin.setEncoding(): a character that arrives in two chunks is
// decoded in the encoding that was set. One child per encoding, in turn.
const encoding = process.env.STDIN_ENCODING_CHILD;
if (encoding) {
  let text = "";
  process.stdin.setEncoding(encoding as BufferEncoding);
  process.stdin.on("data", (chunk) => (text += typeof chunk === "string" ? chunk : "not a string"));
  process.stdin.on("end", () => console.log(JSON.stringify(text)));
  process.stdout.write("ready ");
} else {
  const self = process.argv[1].endsWith(".ts") ? [...process.execArgv, process.argv[1]] : [];
  for (const name of ["utf8", "utf16le", "base64", "base64url", "hex", "latin1"]) {
    const child = spawn(process.execPath, self, {
      env: { ...process.env, STDIN_ENCODING_CHILD: name },
      stdio: ["pipe", "pipe", "inherit"],
    });
    let out = "";
    child.stdout.on("data", (chunk) => (out += chunk));
    await new Promise((resolve) => child.stdout.once("data", resolve));
    const bytes = Buffer.from(name === "utf8" ? "a😀b" : "a😀b\0", name === "utf8" ? "utf8" : "utf16le");
    for (const part of [bytes.subarray(0, 3), bytes.subarray(3, 6), bytes.subarray(6)]) {
      child.stdin.write(part);
      await new Promise((resolve) => setTimeout(resolve, 60));
    }
    child.stdin.end();
    await new Promise((resolve) => child.on("close", resolve));
    console.log(name, out.trim());
  }
}
