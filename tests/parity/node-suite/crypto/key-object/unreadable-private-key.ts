// createPrivateKey() refuses a PEM whose key it cannot read, whatever the header
// says.
import * as crypto from "node:crypto";

const pem = (label: string, body: string) => `-----BEGIN ${label}-----\n${body}\n-----END ${label}-----\n`;
const texts: Record<string, string> = {
  "no key in the body": pem("PRIVATE KEY", "zzzz"),
  "an empty body": pem("PRIVATE KEY", ""),
  "no base64": pem("PRIVATE KEY", "!!!!"),
  "other DER": pem("PRIVATE KEY", "MAMCAQA="),
  RSA: pem("RSA PRIVATE KEY", "zzzz"),
  EC: pem("EC PRIVATE KEY", "zzzz"),
  DSA: pem("DSA PRIVATE KEY", "zzzz"),
  OPENSSH: pem("OPENSSH PRIVATE KEY", "zzzz"),
  "the words": "PRIVATE KEY",
  "only a header": "-----BEGIN PRIVATE KEY-----",
};
function attempt(label: string, run: () => any): void {
  try {
    const key = run();
    console.log(label, key.type, key.asymmetricKeyType);
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}
for (const [name, text] of Object.entries(texts)) {
  attempt(name, () => crypto.createPrivateKey(text));
  attempt(`${name} as { key }`, () => crypto.createPrivateKey({ key: text, format: "pem" }));
  attempt(`${name} as a Buffer`, () => crypto.createPrivateKey(Buffer.from(text)));
}

const pairs: [string, any][] = [
  ["rsa", { modulusLength: 1024 }],
  ["ec", { namedCurve: "prime256v1" }],
  ["ec", { namedCurve: "secp384r1" }],
  ["ec", { namedCurve: "secp521r1" }],
  ["ec", { namedCurve: "secp256k1" }],
  ["ed25519", {}],
  ["x25519", {}],
  ["ml-dsa-44", {}],
  ["ml-kem-512", {}],
];
for (const [type, options] of pairs) {
  const { privateKey } = (crypto as any).generateKeyPairSync(type, options);
  const label = [type, options.namedCurve].filter(Boolean).join(" ");
  attempt(label, () => crypto.createPrivateKey(privateKey.export({ format: "pem", type: "pkcs8" })));
}
