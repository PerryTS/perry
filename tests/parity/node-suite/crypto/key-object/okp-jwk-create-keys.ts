// createPrivateKey / createPublicKey import an Ed25519 or X25519 JWK
// (kty "OKP"), and reject a malformed one with ERR_CRYPTO_INVALID_JWK (#17156).
import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

function flip(text: string): string {
  return (text[0] === "A" ? "B" : "A") + text.slice(1);
}

for (const type of ["ed25519", "x25519"] as const) {
  const pair = crypto.generateKeyPairSync(type as any) as any;
  const privateJwk: any = pair.privateKey.export({ format: "jwk" });
  const publicJwk: any = pair.publicKey.export({ format: "jwk" });
  console.log(type, "jwk", privateJwk.kty, privateJwk.crv, typeof privateJwk.d);

  attempt(`${type} private`, () => {
    const key = crypto.createPrivateKey({ key: privateJwk, format: "jwk" });
    const back: any = key.export({ format: "jwk" });
    return [key.type, key.asymmetricKeyType, back.d === privateJwk.d, back.x === privateJwk.x];
  });
  attempt(`${type} public`, () => {
    const key = crypto.createPublicKey({ key: publicJwk, format: "jwk" });
    return [key.type, key.asymmetricKeyType, (key.export({ format: "jwk" }) as any).x === publicJwk.x];
  });
  attempt(`${type} public from private`, () => {
    const key = crypto.createPublicKey({ key: privateJwk, format: "jwk" });
    return [key.type, key.asymmetricKeyType, (key.export({ format: "jwk" }) as any).x === publicJwk.x];
  });
  attempt(`${type} private from public`, () => crypto.createPrivateKey({ key: publicJwk, format: "jwk" }).type);
  attempt(`${type} private wrong x`, () =>
    crypto.createPrivateKey({ key: { ...privateJwk, x: flip(privateJwk.x) }, format: "jwk" }).type);
  attempt(`${type} short d`, () =>
    crypto.createPrivateKey({ key: { ...privateJwk, d: "AAAA" }, format: "jwk" }).type);
  attempt(`${type} short x`, () =>
    crypto.createPublicKey({ key: { ...publicJwk, x: "AAAA" }, format: "jwk" }).type);
  attempt(`${type} no x`, () =>
    crypto.createPublicKey({ key: { kty: "OKP", crv: publicJwk.crv }, format: "jwk" } as any).type);
  attempt(`${type} null d`, () =>
    crypto.createPrivateKey({ key: { ...privateJwk, d: null }, format: "jwk" } as any).type);
  attempt(`${type} public with a wrong d`, () =>
    crypto.createPublicKey({ key: { ...privateJwk, d: "AAAA" }, format: "jwk" }).type);
  attempt(`${type} padded, standard alphabet`, () => {
    const x = publicJwk.x.replace(/-/g, "+").replace(/_/g, "/") + "=";
    return (crypto.createPublicKey({ key: { ...publicJwk, x }, format: "jwk" }).export({ format: "jwk" }) as any).x === publicJwk.x;
  });
  for (const [name, create] of [["private", crypto.createPrivateKey], ["public", crypto.createPublicKey]] as const) {
    attempt(`${type} ${name} reads each member once`, () => {
      const reads: string[] = [];
      const once: any = {};
      for (const member of ["d", "x", "crv", "kty"]) {
        Object.defineProperty(once, member, {
          get() {
            if (reads.includes(member)) throw new Error(`${member} read twice`);
            reads.push(member);
            return privateJwk[member];
          },
        });
      }
      return [create({ key: once, format: "jwk" }).type, ...reads];
    });
  }
  attempt(`${type} wrong crv`, () =>
    crypto.createPublicKey({ key: { ...publicJwk, crv: "P-256" }, format: "jwk" }).type);
}

const ed = crypto.generateKeyPairSync("ed25519");
const edJwk: any = ed.privateKey.export({ format: "jwk" });
const data = Buffer.from("okp jwk signing");
const signature = crypto.sign(null, data, crypto.createPrivateKey({ key: edJwk, format: "jwk" }));
console.log("ed25519 jwk key verifies:", crypto.verify(null, data, ed.publicKey, signature));
const direct = crypto.sign(null, data, { key: edJwk, format: "jwk" } as any);
console.log("ed25519 direct jwk signs:", crypto.verify(null, data, ed.publicKey, direct));
