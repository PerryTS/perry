// R2 (install by member): crypto members called by name, including members
// whose values the runtime dispatches through the crypto install (Sign/Verify,
// ECDH, KeyObject), with no namespace value or computed access in the program.
import {
  createECDH,
  createHash,
  createHmac,
  createSecretKey,
  createSign,
  createVerify,
  generateKeyPairSync,
  randomBytes,
  randomUUID,
} from "node:crypto";

console.log(randomBytes(16).length, randomBytes(3).toString("hex").length);
console.log(/^[0-9a-f-]{36}$/.test(randomUUID()));
console.log(createHash("sha256").update(JSON.stringify({ a: [1, 2] })).digest("hex"));
const h = createHash("sha256");
h.update("x");
h.update(Buffer.from("y"));
console.log(h.digest("base64"));
console.log(createHmac("sha256", "key").update("data").digest("hex"));

const { privateKey, publicKey } = generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const signer = createSign("SHA256");
signer.update("payload");
const signature = signer.sign(privateKey);
const verifier = createVerify("SHA256");
verifier.update("payload");
console.log(verifier.verify(publicKey, signature), publicKey.type, privateKey.asymmetricKeyType);

const alice = createECDH("prime256v1");
const bob = createECDH("prime256v1");
alice.generateKeys();
bob.generateKeys();
console.log(alice.computeSecret(bob.getPublicKey()).equals(bob.computeSecret(alice.getPublicKey())));

const secret = createSecretKey(Buffer.from("0123456789abcdef"));
console.log(secret.type, secret.symmetricKeySize, secret.export().toString());
