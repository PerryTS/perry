// The encodings of fs.WriteStream and of process.stdout.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "write-encoding-"));
const file = path.join(dir, "out.bin");
const attempt = (name: string, call: () => unknown) => {
  try {
    console.log(name, call());
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
const written = async (options: any, write: (stream: any) => void) => {
  const stream = fs.createWriteStream(file, options);
  const finished = new Promise((resolve) => stream.on("finish", resolve));
  write(stream);
  await finished;
  console.log(fs.readFileSync(file));
};

await written({}, (stream) => {
  stream.write("6b65", "hex");
  stream.write("é", "latin1", () => console.log("written"));
  stream.write("é");
  stream.write(Buffer.from("b"), "buffer");
  attempt("unknown", () => stream.write("a", "nope"));
  attempt("buffer with text", () => stream.write("a", "buffer"));
  stream.end("aGk=", "base64");
});
await written({}, (stream) => {
  console.log(stream.setDefaultEncoding("hex") === stream);
  attempt("refused", () => stream.setDefaultEncoding("nope"));
  stream.write("6b65");
  stream.write("ke", "utf8");
  stream.write("6b", () => {});
  stream.end("ff");
});
await written({ encoding: "latin1" }, (stream) => stream.end("é"));
await written("hex", (stream) => stream.end("6b65"));
// A lone surrogate is U+FFFD in utf8.
await written({}, (stream) => {
  stream.write("a\ud83d");
  stream.write("\ude00", "utf8");
  stream.setDefaultEncoding("utf8");
  stream.end("\ud83d");
});
await written({ encoding: "utf8" }, (stream) => stream.end("a\ud83d", "utf8"));
const fd = fs.openSync(file, "w");
console.log("writeSync", fs.writeSync(fd, "a\ud83d"));
fs.closeSync(fd);
console.log(fs.readFileSync(file));
// A refused write tells its callback.
for (const act of ["end", "destroy"] as const) {
  const stream = fs.createWriteStream(file);
  stream.on("error", () => {});
  // destroy() may race the asynchronous open. Wait for close before
  // removing the directory or the pending open can recreate the file.
  const closed = new Promise<void>((resolve) => stream.on("close", resolve));
  stream[act]();
  await new Promise<void>((resolve) => stream.write("late", (error: any) => { console.log(act, error.code); resolve(); }));
  await closed;
}
attempt("option", () => fs.createWriteStream(file, { encoding: "nope" as any }));
fs.rmSync(dir, { recursive: true });

attempt("stdout", () => process.stdout.write("a", "nope" as any));
process.stdout.write("b2s=\n", "base64");
process.stdout.write("\n");
