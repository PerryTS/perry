import { createPrivateKey, createPublicKey } from "node:crypto";

// An unknown `crv` names the curve; a missing one is a malformed key.
for (const crv of ["nope", "p-256", undefined, 5] as any[]) {
  for (const create of [createPublicKey, createPrivateKey] as any[]) {
    try {
      create({ key: { kty: "EC", crv, x: "AA", y: "AA", d: "AA" }, format: "jwk" });
      console.log(crv, "accepted");
    } catch (error: any) {
      console.log(crv, error.name, error.code, error.message);
    }
  }
}
