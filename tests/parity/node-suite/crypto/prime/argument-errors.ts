// checkPrime and generatePrime validate their arguments as node does, and read
// their options once.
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
const check = (candidate: any, ...options: any[]) =>
  new Promise<void>((resolve) =>
    checkPrime(candidate, ...options, (error: unknown, result: boolean) => {
      console.log("callback", error, result);
      resolve();
    }),
  );
await check(prime);
await check(8n, { checks: 3 });

for (const size of ["x", 0, 1.5, -1, null, undefined, {}] as any[]) {
  attempt("size " + String(size), () => crypto.generatePrimeSync(size));
  attempt("size, callback " + String(size), () => generatePrime(size, never));
}
for (const options of [5, null, [], { safe: 1 }, { bigint: "a" }] as any[]) {
  attempt("generate options " + JSON.stringify(options), () => crypto.generatePrimeSync(32, options));
}
attempt("add too long", () => crypto.generatePrimeSync(32, { add: 2n ** 33n }));
attempt("rem too large", () => crypto.generatePrimeSync(32, { add: 3n, rem: 4n }));

// `add` and `rem` of more than 128 bits, read with getters that collect.
const reads: string[] = [];
const add = 2n ** 140n;
const options = Object.fromEntries([]) as any;
for (const [name, value] of Object.entries({ safe: false, bigint: true, add, rem: 2n ** 135n + 1n })) {
  Object.defineProperty(options, name, {
    get() {
      reads.push(name);
      for (let i = 0; i < 2000; i++) new Uint8Array(64);
      return value;
    },
  });
}
const generated = crypto.generatePrimeSync(256, options) as unknown as bigint;
console.log(generated % add === 2n ** 135n + 1n, crypto.checkPrimeSync(generated), reads.sort().join());
await new Promise<void>((resolve) =>
  generatePrime(256, options, (error: unknown, value: bigint) => {
    console.log(error, value % add === 2n ** 135n + 1n);
    resolve();
  }),
);
