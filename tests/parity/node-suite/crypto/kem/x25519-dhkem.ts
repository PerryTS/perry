// X25519 encapsulate/decapsulate return the RFC 9180 DHKEM(X25519, HKDF-SHA256)
// shared secret, for an imported PEM key and a generated one, and the callback
// forms deliver an operation failure to the callback once, after the call returns.
import crypto from "node:crypto";

const hex = (s: string) => Buffer.from(s, "hex");

// RFC 9180 A.1.1: skRm, enc and the expected shared_secret.
const skR = "4612c550263fc8ad58375df3f557aac531d26850903e55a9f23f21d8534e8ac8";
const enc = "37fda3567bdbd628e88668c3c8d7e97d1d1253b6d4ea6d44c150f741f1bf4431";
const pkcs8 = Buffer.concat([hex("302e020100300506032b656e04220420"), hex(skR)]);
const pem = `-----BEGIN PRIVATE KEY-----\n${pkcs8.toString("base64")}\n-----END PRIVATE KEY-----\n`;
const imported = crypto.createPrivateKey(pem);
console.log("pem decapsulate:", crypto.decapsulate(imported, hex(enc)).toString("hex"));

// DHKEM from the raw X25519 output, built from HMAC-SHA256 as RFC 9180 4.1 states.
const suite = Buffer.concat([Buffer.from("KEM"), hex("0020")]);
const hmac = (key: Buffer, data: Buffer) => crypto.createHmac("sha256", key).update(data).digest();
function dhkem(dh: Buffer, ct: Buffer, pkR: Buffer): Buffer {
  const prk = hmac(Buffer.alloc(0), Buffer.concat([Buffer.from("HPKE-v1"), suite, Buffer.from("eae_prk"), dh]));
  const info = Buffer.concat([hex("0020"), Buffer.from("HPKE-v1"), suite, Buffer.from("shared_secret"), ct, pkR]);
  return hmac(prk, Buffer.concat([info, hex("01")]));
}

// An imported public key: the DHKEM derivation over its raw X25519 output.
const pkR = hex("3948cfe0ad1ddb695d780e59077195da6c56506b027329794ab02bca80815c4d");
const spki = (raw: Buffer) => {
  const der = Buffer.concat([hex("302a300506032b656e032100"), raw]).toString("base64");
  return crypto.createPublicKey(`-----BEGIN PUBLIC KEY-----\n${der}\n-----END PUBLIC KEY-----\n`);
};
const sent = crypto.encapsulate(spki(pkR));
const rawSent = crypto.diffieHellman({ privateKey: imported, publicKey: spki(sent.ciphertext) });
console.log("imported encapsulate is dhkem:", sent.sharedKey.equals(dhkem(rawSent, sent.ciphertext, pkR)));
console.log("imported round trip:", crypto.decapsulate(imported, sent.ciphertext).equals(sent.sharedKey));

// A generated pair: not the raw X25519 output, and decapsulate recovers it.
const pair = crypto.generateKeyPairSync("x25519");
const kem = crypto.encapsulate(pair.publicKey);
const raw = crypto.diffieHellman({ privateKey: pair.privateKey, publicKey: spki(kem.ciphertext) });
console.log("generated is raw dh:", kem.sharedKey.equals(raw));
console.log("generated round trip:", crypto.decapsulate(pair.privateKey, kem.ciphertext).equals(kem.sharedKey));

function failure(label: string, ciphertext: Buffer): Promise<void> {
  return new Promise((resolve) => {
    let calls = 0;
    let returned = false;
    // The callback settles the case; a later turn then counts duplicate deliveries.
    const watchdog = setTimeout(() => {
      console.log(`${label}: calls ${calls}`);
      resolve();
    }, 5000);
    crypto.decapsulate(pair.privateKey, ciphertext, (err: any, value: any) => {
      calls++;
      console.log(`${label}: callback after return ${returned}, code ${err?.code}, value ${value}`);
      if (calls > 1) return;
      clearTimeout(watchdog);
      setTimeout(() => {
        console.log(`${label}: calls ${calls}`);
        resolve();
      }, 20);
    });
    returned = true;
  });
}
await failure("low-order point", Buffer.alloc(32));
await failure("short ciphertext", Buffer.alloc(16, 9));
