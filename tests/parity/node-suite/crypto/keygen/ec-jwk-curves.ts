// JWK encodings of an EC pair name the requested curve, and the key imports
// and signs as one on that curve (#17156).
import * as crypto from "node:crypto";

const data = Buffer.from("message");
const shape = (key: any) =>
  typeof key === "string"
    ? key.split("\n")[0]
    : Object.entries(key).map(([name, value]) =>
        name === "kty" || name === "crv" ? `${name}=${value}` : `${name}:${(value as string).length}`);

for (const namedCurve of ["prime256v1", "P-384", "secp521r1"]) {
  for (const [publicFormat, privateFormat] of [["jwk", "jwk"], ["jwk", "pem"], ["pem", "jwk"]]) {
    const pair: any = crypto.generateKeyPairSync("ec", {
      namedCurve,
      publicKeyEncoding: { type: "spki", format: publicFormat },
      privateKeyEncoding: { type: "pkcs8", format: privateFormat },
    } as any);
    console.log(namedCurve, shape(pair.publicKey), shape(pair.privateKey));
    const load = (key: any) => (typeof key === "string" ? key : { key, format: "jwk" }) as any;
    const publicKey = crypto.createPublicKey(load(pair.publicKey));
    const privateKey = crypto.createPrivateKey(load(pair.privateKey));
    console.log(publicKey.asymmetricKeyDetails, privateKey.asymmetricKeyDetails);
    console.log(crypto.verify("sha256", data, publicKey, crypto.sign("sha256", data, privateKey)));
  }
  const { publicKey, privateKey } = crypto.generateKeyPairSync("ec", { namedCurve });
  console.log(shape(publicKey.export({ format: "jwk" })), shape(privateKey.export({ format: "jwk" })));
}
