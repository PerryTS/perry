import * as crypto from "node:crypto";

const attempt = (label: string, run: () => unknown) => {
  try {
    const value = run();
    console.log(label, Buffer.isBuffer(value) ? value.toString("hex").slice(-16) : value);
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};
const prime = crypto.getDiffieHellman("modp2").getPrime();
const make = (): any => crypto.createDiffieHellman(prime);
const withKey = (key: Buffer) => {
  const dh = make();
  dh.setPrivateKey(key);
  return dh;
};
const small = Buffer.from([2]);

attempt("no public", () => make().getPublicKey());
attempt("no private", () => make().getPrivateKey("nope"));
attempt("no key secret", () => make().computeSecret(small));
attempt("private only", () => withKey(Buffer.from([5])).getPublicKey());
attempt("zero private", () => withKey(Buffer.from([0])).getPrivateKey());
attempt("zero private keys", () => withKey(Buffer.from([0])).generateKeys("hex"));
attempt("zero private secret", () => withKey(Buffer.from([0])).computeSecret(small));
attempt("leading zeros", () => withKey(Buffer.from([0, 5])).getPrivateKey("hex"));
attempt("known public", () => withKey(Buffer.from([5])).generateKeys("hex"));
attempt("known secret", () => withKey(Buffer.from([5])).computeSecret(small, null, "hex").slice(-4));
attempt("secret width", () => withKey(Buffer.from([5])).computeSecret(small).length);

const dh = withKey(Buffer.from([3]));
dh.setPublicKey(Buffer.from([9]));
attempt("set public", () => dh.getPublicKey("hex"));
attempt("regenerated", () => dh.generateKeys("hex") + dh.getPublicKey("hex"));
attempt("chained", () => dh.setPublicKey("08", "hex") === dh && dh.setPrivateKey("03", "hex") === dh);
for (const encoding of ["nope", 5, {}, null, "", "buffer", "HEX", "base64url", "latin1"] as any[]) {
  for (const method of ["getPrime", "getGenerator", "getPublicKey", "getPrivateKey", "generateKeys"]) {
    attempt(`${method} ${String(encoding)}`, () => typeof dh[method](encoding));
  }
}
const fresh = make();
attempt("bad encoding", () => fresh.generateKeys("nope"));
attempt("still generated", () => fresh.getPublicKey().length > 100);

for (const key of [undefined, null, 5, {}] as any[]) {
  for (const method of ["setPrivateKey", "setPublicKey", "computeSecret"]) {
    attempt(`${method} ${String(key)}`, () => dh[method](key));
  }
}
attempt("key encoding", () => dh.setPublicKey("ab", "nope"));
attempt("key encoding on bytes", () => dh.setPublicKey(small, "nope") === dh);
attempt("secret encoding", () => dh.computeSecret("ab", "nope", "nope"));
attempt("secret output", () => dh.computeSecret(small, null, "nope"));

const last = Buffer.from(prime);
last[last.length - 1]--;
attempt("peer empty", () => dh.computeSecret(Buffer.alloc(0)));
attempt("peer 1", () => dh.computeSecret(Buffer.from([1])));
attempt("peer p-1", () => dh.computeSecret(last));
attempt("peer p", () => dh.computeSecret(prime));
attempt("peer longer", () => dh.computeSecret(Buffer.concat([small, prime])));

const { generateKeys, computeSecret } = dh;
console.log("detached", generateKeys.name, computeSecret.name, generateKeys.call(dh, "hex"));
for (const p of [23, 15, 4]) {
  attempt(`generate ${p}`, () => crypto.createDiffieHellman(Buffer.from([p])).generateKeys());
}
attempt("even prime", () => crypto.createDiffieHellman(Buffer.alloc(64, 0xfe)).generateKeys());
attempt("generator p", () => crypto.createDiffieHellman(prime, prime));
attempt("short generator p", () => crypto.createDiffieHellman(small, small).getGenerator("hex"));
attempt("prime too long", () => crypto.createDiffieHellman(Buffer.alloc(4097, 255)));
