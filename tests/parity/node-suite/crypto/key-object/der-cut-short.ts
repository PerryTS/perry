// The errors of a DER key that is empty or ends early, in every call that
// reads one.
import * as crypto from "node:crypto";

const api = crypto as any;
const data = Buffer.from("data");
const rsa = crypto.generateKeyPairSync("rsa", { modulusLength: 1024 });
const ec = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" });
const der = (key: any, type: string): Buffer => key.export({ type, format: "der" });
function attempt(label: string, run: () => any): void {
  try {
    console.log(label, "ok", run()?.type);
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

const keys: [string, string, Buffer][] = [
  ["rsa", "pkcs8", der(rsa.privateKey, "pkcs8")],
  ["rsa", "pkcs1", der(rsa.privateKey, "pkcs1")],
  ["ec", "pkcs8", der(ec.privateKey, "pkcs8")],
  ["ec", "sec1", der(ec.privateKey, "sec1")],
  ["rsa", "spki", der(rsa.publicKey, "spki")],
  ["rsa public", "pkcs1", der(rsa.publicKey, "pkcs1")],
  ["ec", "spki", der(ec.publicKey, "spki")],
];
for (const [name, type, bytes] of keys) {
  for (const length of [0, 1, 2, 3, 4, 8, 40, bytes.length - 1, bytes.length]) {
    const key = { key: bytes.subarray(0, length), format: "der", type };
    const label = `${name} ${type} ${length === bytes.length ? "whole" : length === bytes.length - 1 ? "but one" : length}`;
    attempt(`createPublicKey ${label}`, () => api.createPublicKey(key));
    if (type !== "spki" && name !== "rsa public") attempt(`createPrivateKey ${label}`, () => api.createPrivateKey(key));
  }
}

const cut = (bytes: Buffer, type: string) => ({ key: bytes.subarray(0, 9), format: "der", type });
for (const key of [cut(keys[0][2], "pkcs8"), cut(keys[4][2], "spki"), cut(keys[1][2], "pkcs1")]) {
  attempt(`verify ${key.type}`, () => api.verify("sha256", data, key, data));
  attempt(`Verify ${key.type}`, () => crypto.createVerify("sha256").verify(key as any, data));
  attempt(`publicEncrypt ${key.type}`, () => api.publicEncrypt(key, data));
  if (key.type === "spki") continue;
  attempt(`sign ${key.type}`, () => api.sign("sha256", data, key));
  attempt(`Sign ${key.type}`, () => crypto.createSign("sha256").sign(key as any));
  attempt(`privateDecrypt ${key.type}`, () => api.privateDecrypt(key, data));
}

// Lengths of each form, and bytes that are no DER.
for (const hex of [
  "3005", "308105", "3082", "308201", "30820100", "30847fffffff", "3084ffffffff", "308500000000", "30850000000005",
  "3089", "30ff", "1f", "1f8101", "3f0105", "0205", "04820100",
]) {
  for (const type of ["pkcs8", "sec1"]) {
    attempt(`${hex} ${type}`, () => api.createPrivateKey({ key: Buffer.from(hex, "hex"), format: "der", type }));
  }
  for (const type of ["spki", "pkcs1"]) {
    attempt(`${hex} ${type}`, () => api.createPublicKey({ key: Buffer.from(hex, "hex"), format: "der", type }));
  }
}
