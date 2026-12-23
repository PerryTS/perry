import * as crypto from "node:crypto";

const primes = new Set<string>();
for (const [size, generator] of [[512, 2], [512, 5], [513, 3], [768, 2]]) {
  const dh = crypto.createDiffieHellman(size, generator);
  const hex = dh.getPrime("hex");
  const prime = BigInt("0x" + hex);
  primes.add(hex);
  console.log(size, generator, prime.toString(2).length, dh.verifyError, dh.getGenerator("hex"));
  console.log(" safe", crypto.checkPrimeSync(prime), crypto.checkPrimeSync((prime - 1n) / 2n));
  const residue = generator === 2 ? 24n : generator === 5 ? 60n : 12n;
  console.log(" residue", prime % residue);
}
primes.add(crypto.createDiffieHellman(512).getPrime("hex"));
console.log("distinct", primes.size);

for (const size of [2, 511, 10001]) {
  try {
    console.log(size, crypto.createDiffieHellman(size).getPrime().length);
  } catch (error: any) {
    console.log(size, error.name, error.code, error.message);
  }
}
