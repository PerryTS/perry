// A private key is encrypted with any CBC cipher, as PKCS#8 or, for `pkcs1` and
// `sec1`, as a PEM with `Proc-Type` and `DEK-Info` lines.
import * as crypto from "node:crypto";

const passphrase = "secret passphrase";
const ciphers = ["aes-128-cbc", "aes-192-cbc", "aes-256-cbc", "des-ede3-cbc", "AES-128-CBC", "aes128", "aes192", "aes256", "des3"];
const rsa = crypto.generateKeyPairSync("rsa", { modulusLength: 1024 });
const ec = crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const ed = crypto.generateKeyPairSync("ed25519");
const keys: [string, any, string][] = [
  ["rsa", rsa, "pkcs8"],
  ["rsa", rsa, "pkcs1"],
  ["ec", ec, "pkcs8"],
  ["ec", ec, "sec1"],
  ["ed25519", ed, "pkcs8"],
];

for (const [name, pair, type] of keys) {
  for (const cipher of ciphers) {
    const pem: string = pair.privateKey.export({ type, format: "pem", cipher, passphrase });
    const [begin, ...lines] = pem.split("\n");
    const headers = lines.slice(0, lines.indexOf("") + 1).filter((line) => line.includes(":"));
    console.log(name, type, cipher, begin, headers.map((line) => line.replace(/,[0-9A-F]+$/, (iv) => `,${iv.length - 1} digits`)));
    const key = crypto.createPrivateKey({ key: pem, passphrase });
    const fromPrivate = crypto.createPublicKey({ key: pem, passphrase });
    console.log("  opens", key.equals(pair.privateKey), fromPrivate.equals(pair.publicKey));
    const signature = crypto.sign(name === "ed25519" ? null : "sha256", Buffer.from("a"), { key: pem, passphrase });
    console.log("  signs", crypto.verify(name === "ed25519" ? null : "sha256", Buffer.from("a"), pair.publicKey, signature));
  }
}

const generated: any = crypto.generateKeyPairSync("rsa", {
  modulusLength: 1024,
  publicKeyEncoding: { type: "pkcs1", format: "pem" },
  privateKeyEncoding: { type: "pkcs1", format: "pem", cipher: "aes-128-cbc", passphrase },
});
console.log(generated.privateKey.split("\n").slice(0, 2));
console.log(crypto.createPublicKey({ key: generated.privateKey, passphrase }).equals(crypto.createPublicKey(generated.publicKey)));

const secret = Buffer.from([0, 255, 10]);
for (const phrase of ["", secret]) {
  const pem = rsa.privateKey.export({ type: "pkcs1", format: "pem", cipher: "aes-256-cbc", passphrase: phrase });
  console.log(crypto.createPrivateKey({ key: pem, passphrase: phrase }).equals(rsa.privateKey));
}

// An empty passphrase is refused for `sec1` only.
const empty: any = { format: "pem", cipher: "aes-256-cbc", passphrase: "" };
const attempt = (label: string, run: () => string) => {
  try {
    console.log(label, run().split("\n")[0]);
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};
attempt("sec1, empty", () => ec.privateKey.export({ ...empty, type: "sec1" }) as any);
attempt("sec1, no bytes", () => ec.privateKey.export({ ...empty, type: "sec1", passphrase: Buffer.alloc(0) }) as any);
attempt("pkcs8, empty", () => ec.privateKey.export({ ...empty, type: "pkcs8" }) as any);
attempt("generated, empty", () => (crypto.generateKeyPairSync("ec", { namedCurve: "P-256", privateKeyEncoding: { ...empty, type: "sec1" } } as any) as any).privateKey);
await new Promise<void>((resolve) => {
  crypto.generateKeyPair("ec", { namedCurve: "P-256", privateKeyEncoding: { ...empty, type: "sec1" } } as any, (error: any, publicKey, privateKey) => {
    console.log("generated later, empty", error.name, error.code, error.message, publicKey, privateKey);
    resolve();
  });
  console.log("the call returns");
});
