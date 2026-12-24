// A KeyObject in a key option: the encoding options beside it are not read
import * as crypto from "node:crypto";

const rsa = crypto.generateKeyPairSync("rsa", { modulusLength: 2048 });
const ec = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" });
const ed = crypto.generateKeyPairSync("ed25519");
const data = Buffer.from("data");

const seen: string[] = [];
const options: [string, () => any][] = [
  ["none", () => ({})],
  ["format der", () => ({ format: "der" })],
  ["format der, type pkcs8", () => ({ format: "der", type: "pkcs8" })],
  ["format jwk", () => ({ format: "jwk" })],
  ["format other", () => ({ format: "other" })],
  ["type other", () => ({ type: "other" })],
  ["type number", () => ({ type: 5 })],
  ["passphrase wrong", () => ({ passphrase: "wrong" })],
  ["passphrase number", () => ({ passphrase: 5 })],
  ["passphrase null", () => ({ passphrase: null })],
  ["passphrase KeyObject", () => ({ passphrase: rsa.privateKey })],
  ["der with a passphrase", () => ({ format: "der", type: "pkcs8", passphrase: "wrong" })],
  ["encoding other", () => ({ encoding: "other" })],
  ["getters", () => ({
    get format() { seen.push("format"); return "pem"; },
    get type() { seen.push("type"); return "pkcs8"; },
    get passphrase() { seen.push("passphrase"); return "wrong"; },
  })],
];

function shown(f: () => any): string {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name} ${e.code} ${e.message}`;
  }
}

function withKey(make: () => any, key: any) {
  const o = make();
  Object.defineProperty(o, "key", { value: key, enumerable: true });
  return o;
}

for (const [name, pair, digest] of [["rsa", rsa, "sha256"], ["ec", ec, "sha256"], ["ed25519", ed, null]] as any[]) {
  const signature = crypto.sign(digest, data, pair.privateKey);
  for (const [option, make] of options) {
    seen.length = 0;
    const rows = [
      shown(() => crypto.verify(digest, data, pair.publicKey, crypto.sign(digest, data, withKey(make, pair.privateKey)))),
      shown(() => crypto.verify(digest, data, withKey(make, pair.publicKey), signature)),
      shown(() => crypto.verify(digest, data, withKey(make, pair.privateKey), signature)),
      shown(() => crypto.sign(digest, data, withKey(make, pair.publicKey))),
      shown(() => crypto.createPublicKey(withKey(make, pair.privateKey)).equals(pair.publicKey)),
    ];
    for (const [i, row] of rows.entries()) console.log(`${name}, ${option}, ${i}: ${row}`);
    if (seen.length) console.log("  read:", seen.join(" "));
  }
}

for (const [option, make] of options) {
  console.log("rsa encrypt,", option + ":", shown(() =>
    crypto.privateDecrypt(withKey(make, rsa.privateKey), crypto.publicEncrypt(withKey(make, rsa.publicKey), data))));
}

const secret = crypto.createSecretKey(Buffer.alloc(32, 7));
for (const [option, make] of options) {
  console.log("secret,", option + ":", shown(() => crypto.sign("sha256", data, withKey(make, secret))));
}
