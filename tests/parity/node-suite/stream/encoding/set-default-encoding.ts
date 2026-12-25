// setDefaultEncoding(), and the encoding argument that _write() gets.
import { createCipheriv, createHash } from "node:crypto";
import { PassThrough, Transform, Writable } from "node:stream";

const attempt = (name: string, call: () => unknown) => {
  try {
    console.log(name, call());
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
const show = (name: string, options: any = {}): any =>
  new Writable({ ...options, write(chunk, encoding, callback) { console.log(name, chunk, encoding); callback(); } });

const bytes = show("bytes");
console.log(bytes.setDefaultEncoding("hex") === bytes, bytes._writableState.defaultEncoding);
bytes.write("6b65");
bytes.write("ke", "utf8");
bytes.write("6b", () => {});
bytes.setDefaultEncoding("LATIN1");
console.log(bytes._writableState.defaultEncoding);
bytes.write("é");
for (const value of ["NOPE", undefined, null, 5, ""]) attempt(`refuses ${value}`, () => bytes.setDefaultEncoding(value));
attempt("buffer with text", () => bytes.write("a", "buffer"));
attempt("buffer with bytes", () => bytes.write(Buffer.from("a"), "buffer"));
bytes.end("ff");

const hash = createHash("sha256");
hash.setDefaultEncoding("hex");
hash.end("6b65");
console.log(hash.read().equals(createHash("sha256").update("ke").digest()));
const cipher = createCipheriv("aes-128-cbc", Buffer.alloc(16), Buffer.alloc(16));
cipher.setDefaultEncoding("hex");
cipher.end("6b65");
console.log(cipher.read().toString("hex"));
const pass = new PassThrough();
pass.setDefaultEncoding("base64");
pass.end("aGk=");
console.log(String(pass.read()));

// Text as it is.
const text = show("text", { decodeStrings: false });
text.setDefaultEncoding("hex");
text.write("6b");
text.write("6b", "utf8");
text.write("6b", null);
text.write(Buffer.from("z"), "hex");

// Object mode passes the argument on.
const objects = show("object", { objectMode: true });
objects.setDefaultEncoding("hex");
objects.write({ a: 1 });
objects.write("s");
for (const encoding of [null, 5, "hex", "nope"]) objects.write("s", encoding);
objects.write("s", () => {});
objects.write(Buffer.from("a"));
objects.end("last");
new Transform({
  objectMode: true,
  transform(chunk, encoding, callback) { console.log("transform", chunk, encoding); callback(); },
}).write("s");
createHash("sha256", {
  objectMode: true,
  transform(chunk: any, encoding: any, callback: any) { console.log("hash", chunk, encoding); callback(); },
} as any).write(Buffer.from("a"), "nope" as any);
const many: any = new Writable({
  objectMode: true,
  writev(records, callback) { console.log("writev", records.map((record) => record.encoding)); callback(); },
});
many.cork();
many.write("s");
many.write("s", null);
many.uncork();

// An ended stream checks the argument first.
const ended = show("ended");
ended.on("error", (error: any) => console.log("ended", error.code));
ended.end();
attempt("ended, unknown", () => ended.write("a", "nope"));
attempt("ended", () => ended.write("a"));
