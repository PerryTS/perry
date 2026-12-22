import * as crypto from "node:crypto";

const KeyObject = (crypto as any).KeyObject;

for (const [namedCurve, size] of [["P-256", 32], ["P-384", 48], ["P-521", 66]] as [string, number][]) {
  const pair = (await crypto.webcrypto.subtle.generateKey({ name: "ECDSA", namedCurve }, true, ["sign", "verify"])) as any;
  for (const cryptoKey of [pair.privateKey, pair.publicKey]) {
    const key = KeyObject.from(cryptoKey);
    const jwk = key.export({ format: "jwk" });
    console.log(key.type, key.asymmetricKeyType, key.asymmetricKeyDetails, jwk.crv, Buffer.from(jwk.x!, "base64url").length === size);
  }
}
