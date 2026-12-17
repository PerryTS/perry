// #16810: `getCiphers()` lists only names `createCipheriv` accepts, including
// OpenSSL's aliases of the implemented algorithms, in node's sorted lowercase
// order. Each name round-trips and gives the ciphertext of its canonical name.
import * as crypto from "node:crypto";

const ALIASES: [string, string][] = [
  ["aes128", "aes-128-cbc"],
  ["aes192", "aes-192-cbc"],
  ["aes256", "aes-256-cbc"],
  ["aes-128-wrap", "id-aes128-wrap"],
  ["aes-192-wrap", "id-aes192-wrap"],
  ["aes-256-wrap", "id-aes256-wrap"],
  ["aes128-wrap", "id-aes128-wrap"],
  ["id-aes128-gcm", "aes-128-gcm"],
  ["id-aes192-gcm", "aes-192-gcm"],
  ["id-aes256-gcm", "aes-256-gcm"],
  ["AES128", "aes-128-cbc"],
  ["ID-AES256-GCM", "aes-256-gcm"],
];

function seal(name: string): string {
  const info: any = crypto.getCipherInfo(name);
  const key = Buffer.alloc(info.keyLength, 7);
  const iv = info.ivLength ? Buffer.alloc(info.ivLength, 3) : null;
  const aead = info.mode === "gcm" || info.name === "chacha20-poly1305";
  const plain = Buffer.alloc(32, 0x41);
  const cipher: any = crypto.createCipheriv(name, key, iv);
  const sealed = Buffer.concat([cipher.update(plain), cipher.final()]);
  const tag = aead ? cipher.getAuthTag() : null;
  const decipher: any = crypto.createDecipheriv(name, key, iv);
  if (tag) decipher.setAuthTag(tag);
  const opened = Buffer.concat([decipher.update(sealed), decipher.final()]);
  if (!opened.equals(plain)) throw new Error(`${name} does not round-trip`);
  return `${sealed.toString("hex")}${tag ? " " + tag.toString("hex") : ""}`;
}

const listed = crypto.getCiphers();
for (const [alias, canonical] of ALIASES) {
  const info: any = crypto.getCipherInfo(alias);
  console.log(alias, listed.includes(alias.toLowerCase()), info.name, seal(alias) === seal(canonical));
}
console.log("sorted:", listed.every((name, i) => i === 0 || listed[i - 1] < name));
console.log("lowercase:", listed.every((name) => name === name.toLowerCase()));
console.log("every listed name has cipher info:", listed.every((name) => crypto.getCipherInfo(name) !== undefined));
console.log("aes-256-cbc:", seal("aes-256-cbc"));
console.log("aes-128-gcm:", seal("aes-128-gcm"));
console.log("id-aes256-wrap:", seal("id-aes256-wrap"));
console.log("chacha20-poly1305:", seal("chacha20-poly1305"));

// A key unwrap checks the IV the caller passes.
const kek = Buffer.alloc(16, 7);
const wrapper = crypto.createCipheriv("aes-128-wrap", kek, Buffer.alloc(8, 3));
const wrapped = wrapper.update(Buffer.alloc(16, 0x41));
try {
  crypto.createDecipheriv("aes-128-wrap", kek, Buffer.alloc(8, 0xa6)).update(wrapped);
  console.log("unwrap with another IV: accepted");
} catch (e: any) {
  console.log("unwrap with another IV:", e.message);
}
