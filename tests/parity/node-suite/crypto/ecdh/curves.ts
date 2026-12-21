// createECDH covers the NIST curves Perry generates keys on, and throws for a
// name Node rejects instead of returning undefined (#17011).
import * as crypto from "node:crypto";

for (const curve of ["prime256v1", "secp384r1", "secp521r1"]) {
  const alice = crypto.createECDH(curve);
  const bob = crypto.createECDH(curve);
  const alicePublic = alice.generateKeys();
  const bobPublic = bob.generateKeys("hex", "compressed");
  const aliceSecret = alice.computeSecret(bobPublic, "hex");
  const bobSecret = bob.computeSecret(alicePublic);
  console.log(curve, "public", alicePublic.length, "compressed hex", bobPublic.length);
  console.log(curve, "private", alice.getPrivateKey().length);
  console.log(curve, "secret", aliceSecret.length, aliceSecret.equals(bobSecret));
  const copy = crypto.createECDH(curve);
  copy.setPrivateKey(alice.getPrivateKey());
  console.log(curve, "restored public", copy.getPublicKey().equals(alicePublic));
}

for (const curve of ["no-such-curve", "", "PRIME256V1", "P-256", "secp256r1"]) {
  try {
    crypto.createECDH(curve);
    console.log(JSON.stringify(curve), "no throw");
  } catch (e: any) {
    console.log(JSON.stringify(curve), `${e.name} ${e.code}: ${e.message}`);
  }
}
