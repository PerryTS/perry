import { createSign, createVerify, generateKeyPairSync, sign, verify } from "node:crypto";

// Sign and Verify decode string data in `update`, `write` and `end`.
const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const text = "é€😀\ud83d";
const signs = (bytes: Buffer, signature: Buffer) => verify("sha256", bytes, publicKey, signature);

function report(label: string, run: () => unknown) {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

for (const name of ["utf8", "latin1", "ascii", "utf16le", "base64"] as BufferEncoding[]) {
  const bytes = Buffer.from(text, name);
  const signature = sign("sha256", bytes, privateKey);
  console.log(name, bytes.toString("hex"));
  console.log("update", signs(bytes, createSign("sha256").update(text, name).sign(privateKey)));
  const written = createSign("sha256");
  written.write(text, name);
  console.log("write", signs(bytes, written.sign(privateKey)));
  const ended = createSign("sha256");
  ended.end(text, name);
  console.log("end", signs(bytes, ended.sign(privateKey)));
  console.log("verify", createVerify("sha256").update(text, name).verify(publicKey, signature));
  const verifier = createVerify("sha256");
  verifier.end(text, name);
  console.log("verify end", verifier.verify(publicKey, signature));
}

for (const make of [() => createSign("sha256"), () => createVerify("sha256")] as any[]) {
  report("unknown update", () => typeof make().update(text, "nope"));
  report("object update", () => typeof make().update(text, {}));
  report("odd hex", () => make().update("abc", "hex"));
  report("array buffer", () => make().update(new ArrayBuffer(4)));
  report("number", () => make().update(5));
  report("empty write", () => make().write(text, ""));
  report("unknown write", () => make().write(text, "nope"));
  report("number write", () => make().write(5));
}

report("sign buffer", () =>
  Buffer.isBuffer(createSign("sha256").update("x").sign(privateKey, "buffer" as any)));
report("sign unknown", () => createSign("sha256").update("x").sign(privateKey, "nope" as any));
