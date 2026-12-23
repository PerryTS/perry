import * as crypto from "node:crypto";

const modp14 = crypto.getDiffieHellman("modp14").getPrime();
const primes: [string, Buffer][] = [1, 2, 3, 4, 5, 7, 11, 13, 15, 23, 47].map((p) => [
  String(p),
  Buffer.from([p]),
]);
primes.push(["modp14", modp14], ["512 bits", Buffer.alloc(64, 255)], ["10008 bits", Buffer.alloc(1251, 255)]);
for (const [label, prime] of primes) {
  const flags = [2, 3, 5, 22, 25].map((generator) => crypto.createDiffieHellman(prime, generator).verifyError);
  console.log(label, ...flags);
}
const last = Buffer.from(modp14);
last[last.length - 1]--;
console.log("generator p-1", crypto.createDiffieHellman(modp14, last).verifyError);
// The product of two primes the first twelve Miller-Rabin bases all accept.
console.log("pseudoprime", crypto.checkPrimeSync(318665857834031151167461n));
