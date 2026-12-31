// The JWK of an ML-KEM or ML-DSA key: `kty` "AKP", the algorithm, the public key
// and, for a private key, the seed.
import { createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from "node:crypto";

function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}
const lengths = (jwk: any) => Object.entries(jwk).map(([name, value]: any) => (name === "pub" || name === "priv" ? `${name}: ${value.length}` : `${name}: ${value}`)).join(", ");

for (const type of ["ml-kem-512", "ml-kem-768", "ml-kem-1024", "ml-dsa-44", "ml-dsa-65", "ml-dsa-87"]) {
  const { publicKey, privateKey } = generateKeyPairSync(type as any) as any;
  const jwk = privateKey.export({ format: "jwk" });
  const publicJwk = publicKey.export({ format: "jwk" });
  console.log(type, lengths(jwk));
  console.log(type, lengths(publicJwk), publicJwk.pub === jwk.pub);
  const again = createPrivateKey({ key: jwk, format: "jwk" });
  console.log(type, again.type, again.asymmetricKeyType, again.equals(privateKey));
  console.log(type, createPublicKey({ key: publicJwk, format: "jwk" }).equals(publicKey), createPublicKey({ key: jwk, format: "jwk" }).equals(publicKey));
  if (type.startsWith("ml-dsa")) {
    const data = Buffer.from("a");
    console.log(type, verify(null, data, { key: publicJwk, format: "jwk" } as any, sign(null, data, { key: jwk, format: "jwk" } as any)));
  }
}

const pair = generateKeyPairSync("ml-dsa-44" as any) as any;
const jwk = pair.privateKey.export({ format: "jwk" });
const other = (generateKeyPairSync("ml-dsa-44" as any) as any).privateKey.export({ format: "jwk" });
const changes: Record<string, any> = {
  "no alg": { alg: undefined },
  "unknown alg": { alg: "ML-DSA-45" },
  "alg in lower case": { alg: "ml-dsa-44" },
  "alg of another size": { alg: "ML-DSA-65" },
  "alg is a number": { alg: 44 },
  "no pub": { pub: undefined },
  "empty pub": { pub: "" },
  "short pub": { pub: jwk.pub.slice(4) },
  "pub is a number": { pub: 1 },
  "pub of another key": { pub: other.pub },
  "no priv": { priv: undefined },
  "null priv": { priv: null },
  "empty priv": { priv: "" },
  "short priv": { priv: jwk.priv.slice(4) },
  "priv of another key": { priv: other.priv },
  "padded base64": { priv: Buffer.from(jwk.priv, "base64url").toString("base64"), pub: Buffer.from(jwk.pub, "base64url").toString("base64") },
  "other members": { use: "enc", key_ops: ["nope"], ext: false },
};
for (const [name, change] of Object.entries(changes)) {
  const key = { ...jwk, ...change };
  attempt(`${name}, private`, () => createPrivateKey({ key, format: "jwk" }).equals(pair.privateKey));
  attempt(`${name}, public`, () => createPublicKey({ key, format: "jwk" }).equals(pair.publicKey));
}

// The text of a public key that also holds the private one never gives the seed.
const text = pair.publicKey.export({ type: "spki", format: "pem" }) + pair.privateKey.export({ type: "pkcs8", format: "pem" });
console.log(Object.keys(createPublicKey(text).export({ format: "jwk" })).join());
const emptyBlock = "-----BEGIN PUBLIC KEY-----\nMAA=\n-----END PUBLIC KEY-----\n";
let seen = false;
try {
  seen = "priv" in createPublicKey(emptyBlock + text).export({ format: "jwk" });
} catch {}
console.log("seed in a public JWK", seen);
