import * as crypto from "node:crypto";

const attempt = (label: string, run: () => unknown) => {
  try {
    const value = run();
    console.log(label, Buffer.isBuffer(value) ? value.length : value);
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};
const diffieHellman = crypto.diffieHellman as any;
const pair = (type: string, options?: any): any => (crypto as any).generateKeyPairSync(type, options);
const ec = (namedCurve: string) => pair("ec", { namedCurve });

for (const curve of ["P-256", "P-384", "P-521", "secp256k1"]) {
  const [a, b] = [ec(curve), ec(curve)];
  const secret = diffieHellman({ privateKey: a.privateKey, publicKey: b.publicKey });
  const same = diffieHellman({ privateKey: b.privateKey, publicKey: a.publicKey });
  console.log(curve, secret.length, secret.equals(same));
}

// A fixed pair, whose secret Node knows.
const jwk = {
  kty: "EC",
  crv: "P-256",
  x: "axfR8uEsQkf4vOblY6RA8ncDfYEt6zOg9KE5RdiYwpY",
  y: "T-NC4v4af5uO5-tKfA-eFivOM1drMV7Oy7ZAaDe_UfU",
  d: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAE",
};
const fixed = crypto.createPrivateKey({ key: jwk, format: "jwk" } as any);
console.log("fixed", diffieHellman({ privateKey: fixed, publicKey: fixed }).toString("hex"));

const a = ec("P-256");
const b = ec("P-256");
const other = ec("P-384");
const x = pair("x25519");
const ed = pair("ed25519");
const pem = (key: any) => key.export({ format: "pem", type: key.type === "private" ? "pkcs8" : "spki" });
const run = (privateKey: any, publicKey: any, ...rest: any[]) => () =>
  diffieHellman({ privateKey, publicKey }, ...rest);

attempt("private as public", run(a.privateKey, b.privateKey));
attempt("pem", run(pem(a.privateKey), pem(b.publicKey)));
attempt("pem objects", run({ key: pem(a.privateKey) }, { key: pem(b.publicKey) }));
attempt("curves", run(a.privateKey, other.publicKey));
attempt("x25519 and ec", run(x.privateKey, a.publicKey));
attempt("ec and x25519", run(a.privateKey, x.publicKey));
attempt("ed25519", run(ed.privateKey, ed.publicKey));
attempt("public as private", run(a.publicKey, b.publicKey));
const secretKey = crypto.createSecretKey(Buffer.from([1]));
attempt("secret as private", run(secretKey, b.publicKey));
attempt("secret as public", run(a.privateKey, secretKey));
attempt("not a key", run("x", b.publicKey));
attempt("number private", run(5, b.publicKey));
attempt("number public", run(a.privateKey, 5));
attempt("null public", run(a.privateKey, null));
attempt("no options", () => diffieHellman());
for (const options of [null, 5, "x", [], () => {}, {}, { privateKey: a.privateKey }] as any[]) {
  attempt(`options ${typeof options}`, () => diffieHellman(options));
}

attempt("callback number", run(a.privateKey, b.publicKey, 5));
attempt("callback null", run(a.privateKey, b.publicKey, null));
attempt("callback undefined", run(a.privateKey, b.publicKey, undefined));
attempt("callback types", run(a.privateKey, x.publicKey, () => console.log("not reached")));
attempt("callback secret", run(a.privateKey, b.publicKey, (error: any, secret: any) => {
  console.log("secret", error, secret.length);
  attempt("callback curves", run(a.privateKey, other.publicKey, (error: any, secret: any) => {
    console.log("curves", error.code, error.message, secret);
  }));
}));
