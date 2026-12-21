// #15733: generateKeyPairSync returns KeyObjects (`typeof` "object") when a
// key has no encoding, and the PEM string itself for `format: "pem"`, for
// Ed25519 / X25519 too (node's PKCS#8 / SPKI, not an internal form).
import * as crypto from "node:crypto";
const enc = { publicKeyEncoding: { type: "spki", format: "pem" }, privateKeyEncoding: { type: "pkcs8", format: "pem" } } as const;
const cases: [string, any][] = [["rsa", { modulusLength: 1024 }], ["ec", { namedCurve: "prime256v1" }], ["ec", { namedCurve: "secp384r1" }], ["ed25519", {}], ["x25519", {}], ["ml-dsa-44", {}]];
for (const [type, opts] of cases) {
  const objs: any = crypto.generateKeyPairSync(type as any, opts);
  const pems: any = crypto.generateKeyPairSync(type as any, { ...opts, ...enc });
  console.log(type, "no encoding:", typeof objs.publicKey, objs.publicKey.type, typeof objs.privateKey, objs.privateKey.type);
  console.log(type, "pem:", typeof pems.publicKey, (pems.publicKey as any).type, pems.publicKey.split("\n")[0], pems.privateKey.split("\n")[0]);
  const pub: any = crypto.createPublicKey(pems.publicKey);
  console.log(type, "pem re-import:", typeof pub, pub.type, pub.asymmetricKeyType);
  if (type === "x25519") continue;
  const alg = type === "ed25519" || type.startsWith("ml-dsa") ? null : "sha256";
  const sig = crypto.sign(alg, Buffer.from("m"), pems.privateKey);
  console.log(type, "pem sign/verify:", crypto.verify(alg, Buffer.from("m"), pems.publicKey, sig));
}
