// An EC curve name Node does not accept throws; it never yields a key on
// another curve (#17011).
import * as crypto from "node:crypto";
import { promisify } from "node:util";

const show = (e: any) => `${e.name} ${e.code}: ${e.message}`;
const encodings: Record<string, object> = {
  none: {},
  pem: {
    publicKeyEncoding: { type: "spki", format: "pem" },
    privateKeyEncoding: { type: "pkcs8", format: "pem" },
  },
  jwk: { publicKeyEncoding: { format: "jwk" }, privateKeyEncoding: { format: "jwk" } },
};

for (const curve of ["no-such-curve", "", "secp256r1", "p-256", "P-521 "]) {
  for (const [label, encoding] of Object.entries(encodings)) {
    const options = { namedCurve: curve, ...encoding } as any;
    try {
      crypto.generateKeyPairSync("ec", options);
      console.log("sync", JSON.stringify(curve), label, "no throw");
    } catch (e) {
      console.log("sync", JSON.stringify(curve), label, show(e));
    }
    try {
      crypto.generateKeyPair("ec", options, () => console.log("callback ran"));
      console.log("async", JSON.stringify(curve), label, "no throw");
    } catch (e) {
      console.log("async", JSON.stringify(curve), label, show(e));
    }
    try {
      await promisify(crypto.generateKeyPair)("ec" as any, options);
      console.log("promisify", JSON.stringify(curve), label, "resolved");
    } catch (e) {
      console.log("promisify", JSON.stringify(curve), label, show(e));
    }
  }
}

for (const curve of [5, null, undefined, {}]) {
  try {
    crypto.generateKeyPairSync("ec", { namedCurve: curve } as any);
    console.log("type", String(curve), "no throw");
  } catch (e) {
    console.log("type", String(curve), show(e));
  }
}

for (const options of [undefined, null, 5] as any[]) {
  try {
    crypto.generateKeyPairSync("ec", options);
    console.log("options", options, "no throw");
  } catch (e) {
    console.log("options", options, show(e));
  }
}

for (const curve of ["P-256", "PRIME256v1", "P-384", "SECP384R1", "P-521", "secp521r1"]) {
  const { publicKey } = crypto.generateKeyPairSync("ec", { namedCurve: curve });
  console.log("ok", curve, publicKey.asymmetricKeyDetails!.namedCurve);
}

try {
  (crypto as any).generateKeyPair("ec", () => {});
} catch (e) {
  console.log("no options", show(e));
}
(crypto as any).generateKeyPair("ed25519", (err: any, publicKey: any) =>
  console.log("no options", err, publicKey.asymmetricKeyType));
