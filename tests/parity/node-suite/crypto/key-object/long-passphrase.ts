// OpenSSL reads a passphrase into 1024 bytes: a longer one encrypts a key and
// does not open it.
import * as crypto from "node:crypto";

const { privateKey } = crypto.generateKeyPairSync("rsa", { modulusLength: 1024 });
const show = (name: string, call: () => unknown) => {
  try {
    console.log(name, call());
  } catch (e: any) {
    console.log(name, e.name, e.code, e.message);
  }
};
for (const length of [1024, 1025, 2000]) {
  const passphrase = "a".repeat(length);
  for (const type of ["pkcs8", "pkcs1"] as const) {
    const key = privateKey.export({ type, format: "pem", cipher: "aes-256-cbc", passphrase }) as string;
    show(`${type} ${length}`, () => crypto.createPrivateKey({ key, passphrase }).asymmetricKeyType);
    show(`${type} ${length} sign`, () => crypto.sign("sha256", Buffer.from("x"), { key, passphrase }).length);
    show(`${type} ${length} public`, () => crypto.createPublicKey({ key, passphrase }).asymmetricKeyType);
  }
  const der = privateKey.export({ type: "pkcs8", format: "der", cipher: "aes-256-cbc", passphrase });
  show(`der ${length}`, () => crypto.createPrivateKey({ key: der, format: "der", type: "pkcs8", passphrase }).asymmetricKeyType);
}
