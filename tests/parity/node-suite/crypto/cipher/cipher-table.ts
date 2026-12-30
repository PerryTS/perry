import * as crypto from "node:crypto";

// getCiphers(), getCipherInfo() and createCipheriv() know the same names.
const names = crypto.getCiphers();
const attempt = (label: string, run: () => unknown) => {
  try {
    const v = run();
    console.log(label, typeof v === "object" ? "object" : v);
  } catch (e: any) {
    console.log(label, e.name, e.code, e.message);
  }
};
for (const bits of [128, 192, 256]) {
  for (const mode of ["cbc", "ccm", "cfb", "cfb1", "cfb8", "ctr", "ecb", "gcm", "ofb", "wrap"]) {
    const name = `aes-${bits}-${mode}`;
    const info = crypto.getCipherInfo(name)!;
    console.log(name, names.includes(name), JSON.stringify(info), crypto.getCipherInfo(info.nid)?.name);
  }
}
for (const name of ["id-aes128-ccm", "id-aes192-ccm", "id-aes256-ccm", "des-ede3-cbc", "des3", "DES3", "AES-256-CTR", "chacha20-poly1305"]) {
  console.log(name, names.includes(name), JSON.stringify(crypto.getCipherInfo(name)));
}
let refused = 0;
for (const name of names) {
  const info = crypto.getCipherInfo(name)!;
  try {
    crypto.createCipheriv(name, Buffer.alloc(info.keyLength), info.ivLength ? Buffer.alloc(info.ivLength) : null, { authTagLength: 16 } as any);
  } catch (e: any) {
    if (e.code === "ERR_CRYPTO_UNKNOWN_CIPHER") refused++;
  }
}
console.log("listed but unknown:", refused);
console.log("unknown:", names.includes("aes-128-xyz"), crypto.getCipherInfo("aes-128-xyz"));
attempt("unknown", () => crypto.createCipheriv("aes-128-xyz", Buffer.alloc(16), Buffer.alloc(16)));

for (const [name, options] of [
  ["aes-128-ccm", { ivLength: 7 }], ["aes-128-ccm", { ivLength: 13 }], ["aes-128-ccm", { ivLength: 6 }], ["aes-128-ccm", { ivLength: 14 }],
  ["aes-128-gcm", { ivLength: 0 }], ["aes-128-gcm", { ivLength: 99 }], ["aes-128-ecb", { ivLength: 0 }], ["aes-128-ecb", { ivLength: 16 }],
  ["aes-128-ctr", { ivLength: 12 }], ["aes-128-ctr", { ivLength: 16, keyLength: 16 }], ["aes-128-ctr", { keyLength: 32 }],
  ["des3", { ivLength: 8, keyLength: 24 }], ["des3", { ivLength: 16 }], [904.5, {}], [904, {}], [-1, {}],
] as [any, any][]) {
  console.log(name, JSON.stringify(options), JSON.stringify(crypto.getCipherInfo(name, options)));
}

for (const [name, key, iv] of [["aes-128-ctr", 16, 16], ["aes-192-cfb", 24, 16], ["aes-256-cfb8", 32, 16], ["aes-128-cfb1", 16, 16], ["aes-256-ofb", 32, 16], ["des-ede3-cbc", 24, 8]] as [string, number, number][]) {
  for (const create of [crypto.createCipheriv, crypto.createDecipheriv] as any[]) {
    const at = (k: number, v: number | null) => () => create(name, Buffer.alloc(k), v === null ? null : Buffer.alloc(v));
    attempt(`${name} right`, at(key, iv));
    attempt(`${name} short iv`, at(key, iv - 1));
    attempt(`${name} long iv`, at(key, iv + 1));
    attempt(`${name} empty iv`, at(key, 0));
    attempt(`${name} null iv`, at(key, null));
    attempt(`${name} short key`, at(key - 1, iv));
    attempt(`${name} long key`, at(key + 1, iv));
    attempt(`${name} short key and iv`, at(key - 1, iv - 1));
    const cipher = at(key, iv)();
    attempt(`${name} setAAD`, () => cipher.setAAD(Buffer.from("aad")));
    attempt(`${name} setAuthTag`, () => crypto.createDecipheriv(name, Buffer.alloc(key), Buffer.alloc(iv)) && (cipher as any).setAuthTag?.(Buffer.alloc(16)));
    if (create === crypto.createCipheriv) {
      cipher.final();
      attempt(`${name} getAuthTag`, () => cipher.getAuthTag());
      attempt(`${name} final again`, () => cipher.final());
      attempt(`${name} setAutoPadding after final`, () => cipher.setAutoPadding(true));
    }
  }
}
