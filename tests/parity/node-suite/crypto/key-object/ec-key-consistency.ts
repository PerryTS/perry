// An EC JWK holds one key: its `d` belongs to its point. A SEC1 key without a
// curve belongs to none.
import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

const jwkOf = (namedCurve: string): any =>
  crypto.generateKeyPairSync("ec", { namedCurve }).privateKey.export({ format: "jwk" });
const pad = (text: string): string =>
  Buffer.concat([Buffer.alloc(3), Buffer.from(text, "base64url")]).toString("base64url");

for (const curve of ["prime256v1", "secp384r1", "secp521r1", "secp256k1"]) {
  const jwk = jwkOf(curve);
  const other = jwkOf(curve);
  const keys: Record<string, any> = {
    whole: jwk,
    "zero-padded": { ...jwk, x: pad(jwk.x), y: pad(jwk.y), d: pad(jwk.d) },
    "other d": { ...jwk, d: other.d },
    "other x": { ...jwk, x: other.x },
    "no x": { ...jwk, x: undefined },
    "no y": { ...jwk, y: undefined },
    "no d": { ...jwk, d: undefined },
    "short d": { ...jwk, d: "AQ" },
    "long d": { ...jwk, d: jwk.d + "AAAA" },
    "zero d": { ...jwk, d: "AA" },
    "number d": { ...jwk, d: 1 },
    "number x": { ...jwk, x: 1 },
  };
  for (const [name, key] of Object.entries(keys)) {
    const input: any = { key, format: "jwk" };
    attempt(curve + " private " + name, () => {
      const back: any = crypto.createPrivateKey(input).export({ format: "jwk" });
      return back.d === jwk.d && back.x === jwk.x && back.y === jwk.y;
    });
    attempt(curve + " public " + name, () => {
      const back: any = crypto.createPublicKey(input).export({ format: "jwk" });
      return back.x === jwk.x && back.y === jwk.y && back.d === undefined;
    });
  }
}

const scalar = "0420" + "11".repeat(32);
const sec1: Record<string, string> = {
  "no curve": "3025020101" + scalar,
  secp256k1: "302e020101" + scalar + "a00706052b8104000a",
  prime256v1: "3031020101" + scalar + "a00a06082a8648ce3d030107",
};
for (const [name, hex] of Object.entries(sec1)) {
  const der = Buffer.from(hex, "hex");
  const lines = der.toString("base64").match(/.{1,64}/g)!.join("\n");
  const pem = `-----BEGIN EC PRIVATE KEY-----\n${lines}\n-----END EC PRIVATE KEY-----\n`;
  const curveOf = (key: any) => key.asymmetricKeyDetails.namedCurve;
  attempt("der " + name, () => curveOf(crypto.createPrivateKey({ key: der, format: "der", type: "sec1" })));
  attempt("pem " + name, () => curveOf(crypto.createPrivateKey(pem)));
  attempt("public " + name, () => curveOf(crypto.createPublicKey(pem)));
  attempt("sign " + name, () => crypto.sign("sha256", der, pem).length > 0);
  attempt("createSign " + name, () => crypto.createSign("sha256").sign(pem).length > 0);
}
