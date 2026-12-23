import { createHash, createHmac } from "node:crypto";

// Hash and Hmac decode string data by UTF-16 code unit in every encoding.
const text = "é€😀\ud83d";
const names: any[] = [
  "utf8", "latin1", "LATIN1", "binary", "ascii", "utf16le", "ucs-2", "base64", "base64url",
  "nope", "", undefined, null, 5, {},
];

function report(label: string, run: () => string) {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

for (const name of names) {
  const label = typeof name === "object" ? JSON.stringify(name) : String(name);
  report(`hash ${label}`, () => createHash("sha256").update(text, name).digest("hex"));
  report(`hmac ${label}`, () => createHmac("sha256", "key").update(text, name).digest("hex"));
}

for (const name of ["utf8", "latin1", "utf16le"] as const) {
  const hash = createHash("sha256");
  hash.write(text, name);
  hash.end(text, name);
  console.log("stream", name, hash.digest("hex"));
}

report("noisy base64", () => createHash("sha256").update("aGk=\n é", "base64").digest("hex"));
report("odd hex", () => createHash("sha256").update("abc", "HEX" as any).digest("hex"));
report("view ignores encoding", () =>
  createHash("sha256").update(Buffer.from("abc"), "hex" as any).digest("hex"));
for (const data of [new ArrayBuffer(4), new SharedArrayBuffer(4)] as any[]) {
  report("buffer object", () => createHash("sha256").update(data).digest("hex"));
  report("buffer object", () => createHmac("sha256", "key").update(data).digest("hex"));
}
