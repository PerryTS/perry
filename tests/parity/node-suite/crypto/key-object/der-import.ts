import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

function attempt(label: string, run: () => crypto.KeyObject) {
  try {
    const key = run();
    console.log(label, key.type, key.asymmetricKeyType);
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

for (const [type, options] of [
  ["rsa", { modulusLength: 1024 }],
  ["ec", { namedCurve: "prime256v1" }],
  ["ed25519", {}],
  ["x25519", {}],
] as [any, any][]) {
  const { privateKey, publicKey } = crypto.generateKeyPairSync(type, options) as any;
  const traditional = { rsa: "pkcs1", ec: "sec1" }[type as string];
  for (const encoding of ["pkcs8", traditional].filter(Boolean)) {
    const key = privateKey.export({ format: "der", type: encoding });
    const input = { key, format: "der", type: encoding } as any;
    console.log(type, encoding, crypto.createPrivateKey(input).equals(privateKey), crypto.createPublicKey(input).equals(publicKey));
    const pem = privateKey.export({ format: "pem", type: encoding });
    console.log(type, encoding, pem.split("\n")[0], crypto.createPrivateKey(pem).equals(privateKey));
  }
  for (const encoding of ["spki", type === "rsa" && "pkcs1"].filter(Boolean)) {
    const key = publicKey.export({ format: "der", type: encoding });
    console.log(type, encoding, crypto.createPublicKey({ key, format: "der", type: encoding } as any).equals(publicKey));
    console.log(type, encoding, publicKey.export({ format: "pem", type: encoding }).split("\n")[0]);
  }
  const encrypted = privateKey.export({ format: "der", type: "pkcs8", cipher: "aes-256-cbc", passphrase: "secret" });
  const input = { key: encrypted, format: "der", type: "pkcs8" } as any;
  attempt("passphrase", () => crypto.createPrivateKey({ ...input, passphrase: "secret" }));
  attempt("missing passphrase", () => crypto.createPrivateKey(input));
  attempt("wrong passphrase", () => crypto.createPrivateKey({ ...input, passphrase: "other" }));

  const key = privateKey.export({ format: "der", type: "pkcs8" });
  for (const encoding of [undefined, "spki", "bad", 5]) {
    attempt(`type ${encoding}`, () => crypto.createPrivateKey({ key, format: "der", type: encoding } as any));
  }
  const spki = publicKey.export({ format: "der", type: "spki" });
  attempt("public as sec1", () => crypto.createPrivateKey({ key: spki, format: "der", type: "sec1" }));
  for (const bad of [undefined, null, {}, { format: "pem" }, { format: "x", type: "pkcs8" }, { type: "pkcs8" }, { format: "der", type: "spki" }]) {
    attempt(`export ${JSON.stringify(bad)}`, () => privateKey.export(bad));
  }
}
