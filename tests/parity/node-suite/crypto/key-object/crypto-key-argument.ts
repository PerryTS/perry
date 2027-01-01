// The functions of node:crypto take a CryptoKey where they take a KeyObject.
import * as crypto from "node:crypto";
process.noDeprecation = true;
const subtle: any = crypto.webcrypto.subtle;
const c: any = crypto;
const run = (name: string, f: () => any) => {
  try { console.log(name, f()); } catch (e: any) { console.log(name, e.name, e.code); }
};
const ec = await subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
const ecdh = await subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, true, ["deriveBits"]);
const rsa = await subtle.generateKey(
  { name: "RSA-OAEP", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" },
  true,
  ["encrypt", "decrypt"],
);
const aes = await subtle.generateKey({ name: "AES-GCM", length: 128 }, true, ["encrypt", "decrypt"]);
const data = Buffer.from("x");
const good = crypto.sign("sha256", data, crypto.KeyObject.from(ec.privateKey));

run("sign", () => c.verify("sha256", data, ec.publicKey, c.sign("sha256", data, ec.privateKey)));
run("sign with options", () => c.sign("sha256", data, { key: ec.privateKey, dsaEncoding: "ieee-p1363" }).length);
run("sign with a public key", () => c.sign("sha256", data, ec.publicKey));
run("sign with a secret key", () => c.sign("sha256", data, aes));
run("verify", () => c.verify("sha256", data, ec.publicKey, good));
run("verify with the private key", () => c.verify("sha256", data, ec.privateKey, good));
run("verify other data", () => c.verify("sha256", Buffer.from("y"), ec.publicKey, good));
run("verify with a secret key", () => c.verify("sha256", data, aes, good));
run("createSign", () => crypto.createVerify("sha256").update("x")
  .verify(ec.publicKey, crypto.createSign("sha256").update("x").sign(ec.privateKey)));
run("publicEncrypt", () => c.privateDecrypt(rsa.privateKey, c.publicEncrypt(rsa.publicKey, data)).toString());
run("createPublicKey", () => c.createPublicKey(ec.privateKey).type);
run("createPublicKey of a public key", () => c.createPublicKey(ec.publicKey));
run("createPublicKey of a secret key", () => c.createPublicKey(aes));
run("createPrivateKey", () => c.createPrivateKey(ec.privateKey));
run("createSecretKey", () => c.createSecretKey(aes));
run("diffieHellman", () => c.diffieHellman({ privateKey: ecdh.privateKey, publicKey: ecdh.publicKey }).length);
