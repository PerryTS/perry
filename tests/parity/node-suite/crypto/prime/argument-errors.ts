// checkPrime and generatePrime validate their arguments as node does, and the
// callback form does not test the number on the calling thread.
import * as crypto from "node:crypto";
import { Buffer } from "node:buffer";

function attempt(label: string, run: () => unknown): void {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, "threw", error.name, error.code, error.message);
  }
}

const values: any[] = [1.1, 7, {}, "x", null, undefined, true, -7n, 0n, 1n, 7n, 8n];
values.push(new Uint8Array([7]), Buffer.from([8]), new Uint8Array([7]).buffer, new DataView(new Uint8Array([8]).buffer));
for (const value of values) {
  const label = typeof value + " " + String(value);
  attempt("checkPrimeSync " + label, () => crypto.checkPrimeSync(value));
  if (value !== undefined && value !== 0n) {
    attempt("add " + label, () => typeof crypto.generatePrimeSync(32, { add: value }));
  }
}
attempt("rem", () => crypto.generatePrimeSync(32, { add: 8n, rem: 1.1 as any }));

for (const checks of [1.5, -1, "1", null, undefined, 5, 2 ** 31] as any[]) {
  attempt("checks " + String(checks), () => crypto.checkPrimeSync(7n, { checks }));
}
for (const options of [5, null, "x", []] as any[]) {
  attempt("options " + JSON.stringify(options), () => crypto.checkPrimeSync(7n, options));
}

const { checkPrime, generatePrime } = crypto as any;
const never = () => console.log("called");
attempt("no callback", () => checkPrime(7n));
attempt("options without callback", () => checkPrime(7n, {}));
attempt("number callback", () => checkPrime(7n, {}, 1));
attempt("generatePrime without callback", () => generatePrime(32));
attempt("callback, number candidate", () => checkPrime(1.1, never));
attempt("callback, negative candidate", () => checkPrime(-7n, never));
attempt("callback, checks", () => checkPrime(7n, { checks: -1 }, never));

const prime = crypto.getDiffieHellman("modp15").getPrime();
const start = performance.now();
console.log("modp15", crypto.checkPrimeSync(prime));
const sync = performance.now() - start;
const check = (candidate: any, ...options: any[]) =>
  new Promise<void>((resolve) =>
    checkPrime(candidate, ...options, (error: unknown, result: boolean) => {
      console.log("callback", error, result);
      resolve();
    }),
  );
const before = performance.now();
const pending = check(prime);
console.log("returns before the test ends", (performance.now() - before) * 4 < sync);
await pending;
await check(8n, { checks: 3 });
