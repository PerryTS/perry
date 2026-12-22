import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

const N = 0xfffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141n;
const data = Buffer.from("secp256k1 parity");

function attempt(label: string, run: () => unknown) {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
}

// The scalar 1: its public key is the generator, so every encoding is fixed.
const jwk = {
  kty: "EC",
  crv: "secp256k1",
  x: "eb5mfvncu6xVoGKVzocLBwKb_NstzijZWfKBWxb4F5g",
  y: "SDradyajxGVdpPv8DhEIqP0XtEimhVQZnEfQj_sQ1Lg",
  d: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAE",
};
const one = crypto.createPrivateKey({ key: jwk as any, format: "jwk" });
const generator = crypto.createPublicKey({ key: jwk as any, format: "jwk" });

console.log("types:", one.type, one.asymmetricKeyType, generator.type, generator.asymmetricKeyType);
console.log("details:", one.asymmetricKeyDetails, generator.asymmetricKeyDetails);
console.log("jwk:", one.export({ format: "jwk" }), generator.export({ format: "jwk" }));
for (const type of ["pkcs8", "sec1"] as const) {
  const der = one.export({ format: "der", type });
  const pem = one.export({ format: "pem", type }) as string;
  console.log(type, der.toString("hex"));
  console.log(pem);
  const keys = [crypto.createPrivateKey({ key: der, format: "der", type }), crypto.createPrivateKey(pem)];
  console.log(type, "imported:", keys.map((key) => key.equals(one) && key.asymmetricKeyDetails?.namedCurve));
}
const spki = generator.export({ format: "der", type: "spki" });
console.log("spki", spki.toString("hex"));
console.log(generator.export({ format: "pem", type: "spki" }));
console.log("spki imported:", crypto.createPublicKey({ key: spki, format: "der", type: "spki" }).equals(generator));
const encrypted = one.export({ format: "pem", type: "pkcs8", cipher: "aes-256-cbc", passphrase: "secret" });
console.log("encrypted imported:", crypto.createPrivateKey({ key: encrypted, passphrase: "secret" }).equals(one));

for (const crv of ["SECP256K1", "K-256"]) {
  attempt(`crv ${crv}:`, () => crypto.createPublicKey({ key: { ...jwk, crv } as any, format: "jwk" }).type);
}

// Signatures OpenSSL made with the scalar 1.
for (const [digest, signature] of [
  ["sha1", "MEYCIQCOghK0kr+UEyXHJ+06RFU9zi7h7ZbJIAUStMIwhSnIlgIhANibFYKOQu3nJ0COUEt0rV5UONFX4zR6ZMFN9vgRknC0"],
  ["sha512", "MEUCIAuci0IZt0o5D3L8CMhW/NeYWkan+WYCMg+o8+rAoI6FAiEAq3QxJrT0zgCXCuvB6honSnmHw4jEdca1FFq2RumOiv0="],
]) {
  console.log(digest, "from OpenSSL:", crypto.verify(digest, data, generator, Buffer.from(signature, "base64")));
}

for (const namedCurve of ["secp256k1", "SECP256K1"]) {
  const pair = crypto.generateKeyPairSync("ec", { namedCurve });
  console.log(namedCurve, pair.privateKey.asymmetricKeyDetails, pair.publicKey.asymmetricKeyDetails);
  for (const digest of ["sha1", "sha256", "sha384", "sha512"]) {
    const der = crypto.sign(digest, data, pair.privateKey);
    const streamed = crypto.createSign(digest).update(data).sign(pair.privateKey);
    console.log(
      digest,
      crypto.verify(digest, data, pair.publicKey, der),
      crypto.createVerify(digest).update(data).verify(pair.publicKey, streamed),
      crypto.verify(digest, Buffer.from("tampered"), pair.publicKey, der),
    );
  }
  // (r, s) and (r, n - s) both sign the message; OpenSSL takes either.
  const publicKey = { key: pair.publicKey, dsaEncoding: "ieee-p1363" } as const;
  const signature = crypto.sign("sha256", data, { key: pair.privateKey, dsaEncoding: "ieee-p1363" });
  const s = BigInt("0x" + signature.subarray(32).toString("hex"));
  const mirrored = Buffer.concat([
    signature.subarray(0, 32),
    Buffer.from((N - s).toString(16).padStart(64, "0"), "hex"),
  ]);
  console.log("p1363:", signature.length, crypto.verify("sha256", data, publicKey, signature));
  console.log("mirrored:", crypto.verify("sha256", data, publicKey, mirrored));
}

const p256 = crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1" });
const other = crypto.sign("sha256", data, one);
console.log("other curve:", crypto.verify("sha256", data, p256.publicKey, other));
console.log("listed:", crypto.getCurves().includes("secp256k1"));
