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
  const private_ = alice.getPrivateKey();
  console.log(curve, "private has no leading zero", private_[0] !== 0);
  console.log(curve, "secret", aliceSecret.length, aliceSecret.equals(bobSecret));
  const copy = crypto.createECDH(curve);
  copy.setPrivateKey(private_);
  console.log(curve, "restored public", copy.getPublicKey().equals(alicePublic));
}

const attempt = (label: string, run: () => unknown) => {
  try {
    console.log(label, run());
  } catch (e: any) {
    console.log(label, `${e.name} ${e.code}: ${e.message}`);
  }
};

// Private key 2 exports as one byte, and that export restores it.
for (const [curve, width] of [["prime256v1", 32], ["secp384r1", 48], ["secp521r1", 66]] as const) {
  const key: any = crypto.createECDH(curve);
  attempt("no public key", () => key.getPublicKey());
  attempt("no private key", () => key.getPrivateKey());
  attempt("chains", () => key.setPrivateKey("02", "hex") === key);
  attempt("short export", () => key.getPrivateKey("hex"));
  attempt("base64", () => key.setPrivateKey(key.getPrivateKey("base64"), "base64").getPrivateKey("base64url"));
  for (const format of ["compressed", "uncompressed", "hybrid", "other"]) {
    attempt(format, () => key.getPublicKey("hex", format));
    attempt(`convertKey ${format}`, () =>
      crypto.ECDH.convertKey(key.getPublicKey(), curve, undefined, "hex", format as any));
  }
  for (const bad of [Buffer.alloc(width), Buffer.alloc(width, 255), Buffer.alloc(0), 5]) {
    attempt("bad private key", () => key.setPrivateKey(bad));
  }
  attempt("kept", () => key.getPrivateKey("hex"));
  for (const bad of [Buffer.from([4, 1, 2]), Buffer.alloc(0), Buffer.from([0]), 5]) {
    attempt("bad peer", () => key.computeSecret(bad));
  }
  attempt("bad encoding", () => key.getPublicKey("nope"));
  const peer = crypto.createECDH(curve);
  peer.setPrivateKey("03", "hex");
  attempt("secret", () => key.computeSecret(peer.getPublicKey(null as any, "hybrid"), null, "hex"));
  attempt("convertKey bad", () => crypto.ECDH.convertKey(Buffer.from([4, 1]), curve));
}

// Called directly, and as a value.
const { createECDH } = crypto;
for (const curve of ["no-such-curve", "", "PRIME256V1", "P-256", "secp256r1", undefined, 5] as any[]) {
  attempt(`direct ${curve}`, () => typeof crypto.createECDH(curve));
  attempt(`value ${curve}`, () => typeof createECDH(curve));
  attempt(`convertKey ${curve}`, () => crypto.ECDH.convertKey(Buffer.from([4, 1]), curve));
}
attempt("value secp384r1", () => createECDH("secp384r1").generateKeys().length);
