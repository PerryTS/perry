// Every setAAD() call adds to the authenticated data, and a mode without
// authentication refuses the call.
import { createCipheriv, createDecipheriv } from "node:crypto";

const key = Buffer.alloc(32, 1);
const iv = Buffer.alloc(12, 2);

function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

const algorithms: [any, number][] = [
  ["aes-128-gcm", 16],
  ["aes-192-gcm", 24],
  ["aes-256-gcm", 32],
  ["chacha20-poly1305", 32],
];
for (const [algorithm, keyLength] of algorithms) {
  const options: any = { authTagLength: 16 };
  const seal = (parts: any[]): [string, Buffer] => {
    const cipher: any = createCipheriv(algorithm, key.subarray(0, keyLength), iv, options);
    for (const part of parts) cipher.setAAD(part);
    const text = cipher.update("x", "utf8", "hex") + cipher.final("hex");
    return [text, cipher.getAuthTag()];
  };
  const [text, tag] = seal([Buffer.from("abc")]);
  const same = (parts: any[]) => seal(parts)[1].equals(tag);
  console.log(algorithm, tag.toString("hex"));
  console.log("in parts", same([Buffer.from("a"), Buffer.alloc(0), "bc"]), "the last part", same(["bc"]));
  const open = (parts: any[]) => {
    const decipher: any = createDecipheriv(algorithm, key.subarray(0, keyLength), iv, options);
    decipher.setAuthTag(tag);
    for (const part of parts) decipher.setAAD(part);
    return decipher.update(text, "hex", "utf8") + decipher.final("utf8");
  };
  attempt("open in parts", () => open(["ab", Buffer.from("c")]));
  attempt("open a wrong part", () => open(["a", "c"]));
}

for (const algorithm of ["aes-256-cbc", "aes-256-ecb"]) {
  const blockIv = algorithm.endsWith("ecb") ? null : Buffer.alloc(16);
  for (const [name, make] of [["cipher", createCipheriv], ["decipher", createDecipheriv]] as [string, any][]) {
    attempt(`${algorithm} ${name}`, () => make(algorithm, key, blockIv).setAAD(Buffer.from("a")));
    attempt(`${algorithm} ${name} type`, () => make(algorithm, key, blockIv).setAAD(1));
  }
}

const gcm = (): any => createCipheriv("aes-256-gcm", key, iv);
attempt("returns the cipher", () => {
  const cipher = gcm();
  return cipher.setAAD("a") === cipher;
});
attempt("after update", () => {
  const cipher = gcm();
  cipher.update("x");
  cipher.setAAD("a");
});
attempt("a refused call adds nothing", () => {
  const cipher = gcm();
  cipher.setAAD("a");
  try {
    cipher.setAAD({});
  } catch (error: any) {
    console.log(error.code);
  }
  cipher.setAAD("bc");
  cipher.update("x");
  cipher.final();
  return cipher.getAuthTag().toString("hex");
});
