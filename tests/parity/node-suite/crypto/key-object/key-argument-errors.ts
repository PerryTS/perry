// What a key argument may not be: a KeyObject where one is made, `null`, a
// `format` that names none, and a missing signature.
import crypto from "node:crypto";

const api = crypto as any;
const { privateKey, publicKey } = crypto.generateKeyPairSync("rsa", { modulusLength: 2048 });
const secret = crypto.createSecretKey(Buffer.from("secret"));
const pem = privateKey.export({ type: "pkcs8", format: "pem" });
const data = Buffer.from("data");
const signature = crypto.sign("sha256", data, privateKey);
const attempt = (name: string, run: () => any) => {
  try {
    const value = run();
    console.log(name, "ok", value?.type ?? typeof value);
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};

const objects: [string, any][] = [["public", publicKey], ["private", privateKey], ["secret", secret]];
for (const [name, key] of objects) {
  attempt(`createPublicKey ${name}`, () => api.createPublicKey(key));
  attempt(`createPublicKey {${name}}`, () => api.createPublicKey({ key }));
  attempt(`createPrivateKey ${name}`, () => api.createPrivateKey(key));
  attempt(`createPrivateKey {${name}}`, () => api.createPrivateKey({ key }));
}

const calls: [string, (key: any) => any][] = [
  ["createPrivateKey", (key) => api.createPrivateKey(key)],
  ["createPublicKey", (key) => api.createPublicKey(key)],
  ["sign", (key) => api.sign("sha256", data, key)],
  ["verify", (key) => api.verify("sha256", data, key, signature)],
  ["Sign", (key) => api.createSign("sha256").update(data).sign(key)],
  ["Verify", (key) => api.createVerify("sha256").update(data).verify(key, signature)],
  ["publicEncrypt", (key) => api.publicEncrypt(key, data)],
  ["privateDecrypt", (key) => api.privateDecrypt(key, api.publicEncrypt(publicKey, data))],
];
const keys: [string, any][] = [
  ["null", null],
  ["format x", { key: pem, format: "x" }],
  ["format JWK", { key: pem, format: "JWK" }],
  ["format null", { key: pem, format: null }],
  ["format pem", { key: pem, format: "pem" }],
];
for (const [call, run] of calls) {
  for (const [name, key] of keys) attempt(`${call} ${name}`, () => run(key));
}
attempt("KeyObject with a format", () => api.sign("sha256", data, { key: privateKey, format: "x" }));

const verify = () => crypto.createVerify("sha256").update(data) as any;
attempt("no arguments", () => verify().verify());
attempt("no signature", () => verify().verify(publicKey));
attempt("undefined key", () => api.verify("sha256", data, undefined, signature));
attempt("sign to an unknown encoding", () => api.createSign("sha256").update(data).sign(privateKey, "x"));
attempt("bad key and unknown encoding", () => api.createSign("sha256").sign("no key", "x"));

for (const key of [secret, publicKey]) attempt("createSecretKey", () => api.createSecretKey(key));
for (const encoding of ["buffer", "hex", "x"]) {
  attempt(`createSecretKey ${encoding}`, () => {
    const key = api.createSecretKey("61", encoding);
    console.log(key.export().toString("hex"));
    return key;
  });
}
