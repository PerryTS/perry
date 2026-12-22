import * as crypto from "node:crypto";

const attempt = (label: string, run: () => unknown) => {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, error.name, error.code, error.message);
  }
};
const digest = (bytes: Buffer) => crypto.createHash("sha256").update(bytes).digest("hex");

for (const name of ["modp1", "modp2", "modp5", "modp14", "modp15", "modp16", "modp17", "modp18"]) {
  const group = crypto.getDiffieHellman(name);
  const prime = group.getPrime();
  console.log(name, prime.length * 8, digest(prime), group.getGenerator("hex"), group.verifyError);
}
console.log("case", crypto.getDiffieHellman("MODP14").getPrime().length);
console.log("alias", crypto.createDiffieHellmanGroup("modp15").getPrime().length);
console.log("constructor", new crypto.DiffieHellmanGroup("modp16").getPrime().length);

for (const name of ["modp3", "modp19", "", undefined, null, 5, {}] as any[]) {
  attempt(`unknown ${String(name)}`, () => crypto.getDiffieHellman(name));
}
attempt("unknown alias", () => crypto.createDiffieHellmanGroup("nope"));
attempt("unknown constructor", () => new crypto.DiffieHellmanGroup("nope"));

const group: any = crypto.getDiffieHellman("modp14");
console.log("setters", group.setPrivateKey, group.setPublicKey, "setPrivateKey" in group);
try {
  group.setPrivateKey(Buffer.from([5]));
} catch (error: any) {
  console.log("call setter", error.name);
}

const alice = crypto.getDiffieHellman("modp14");
const bob = crypto.createDiffieHellman(alice.getPrime(), alice.getGenerator());
alice.generateKeys();
bob.generateKeys();
const secret = alice.computeSecret(bob.getPublicKey());
console.log("secret", secret.length, secret.equals(bob.computeSecret(alice.getPublicKey())));
const bits = (hex: string) => BigInt("0x" + hex).toString(2).length;
for (const dh of [alice, bob]) {
  // Node draws the exponent below 2^225 for this group.
  const length = bits(dh.getPrivateKey("hex"));
  console.log("private length", length > 180 && length <= 225);
}
