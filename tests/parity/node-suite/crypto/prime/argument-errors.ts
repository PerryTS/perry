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

// OpenSSL refuses these; an empty value never stands for a prime.
for (const size of [1, 2, 3, 4, 5, 6]) {
  for (const extra of [{}, { safe: true }]) {
    attempt("size " + size + " " + JSON.stringify(extra), () => {
      const value = crypto.generatePrimeSync(size, { ...extra, bigint: true } as any) as unknown as bigint;
      return value.toString(2).length + " " + crypto.checkPrimeSync(value);
    });
  }
}
attempt("size 1, add", () => crypto.generatePrimeSync(1, { add: 2n }));
attempt("add 0", () => crypto.generatePrimeSync(32, { add: 0n }));
attempt("add 0, rem 0", () => crypto.generatePrimeSync(32, { add: 0n, rem: 0n }));
attempt("size 1, add 0", () => crypto.generatePrimeSync(1, { add: 0n }));
for (let i = 0; i < 20; i++) {
  const value = crypto.generatePrimeSync(8, { add: 200n, rem: 11n });
  if (new Uint8Array(value)[0] !== 211) console.log("wrong prime", value);
}
console.log(crypto.generatePrimeSync(32) instanceof ArrayBuffer);
console.log((crypto.generatePrimeSync(2100, { bigint: true }) as unknown as bigint).toString(2).length);
const generate = (...args: any[]) =>
  new Promise<void>((resolve) =>
    generatePrime(...args, (error: any, value: any) => {
      console.log(args[0], error?.code, error?.message, value?.byteLength);
      resolve();
    }),
  );
await generate(1);
await generate(32, { add: 0n });
await generate(1200, {});
attempt("callback, undefined options", () => generatePrime(16, undefined, never));
attempt("callback, null options", () => generatePrime(16, null, never));
attempt("callback, wrong option", () => generatePrime(1, { safe: 1 }, never));
await new Promise<void>((resolve) => checkPrime(7n, undefined, (...result: unknown[]) => resolve(console.log(...result))));

// Any object but an array or a function holds options.
class Checks { checks = 1; }
const optionObjects: Record<string, any> = {
  buffer: Buffer.from("a"), typed: new Float64Array(1), view: new DataView(new ArrayBuffer(2)), arrayBuffer: new ArrayBuffer(1),
  date: new Date(0), map: new Map(), error: new Error("x"), promise: Promise.resolve(), instance: new Checks(),
  bare: Object.create(null), proxy: new Proxy({}, {}), hash: crypto.createHash("sha1"), function: () => 1, symbol: Symbol("a"), array: [1], bigint: 1n,
};
for (const [name, value] of Object.entries(optionObjects)) {
  attempt("check options " + name, () => crypto.checkPrimeSync(7n, value));
  attempt("generate options " + name, () => crypto.generatePrimeSync(8, value).byteLength);
}

// Direct calls: no argument, and more than the function takes.
const direct = crypto as any as typeof crypto & Record<string, any>;
let evaluated = 0;
const count = (value: any): any => (evaluated++, value);
// @ts-ignore
attempt("direct", () => crypto.checkPrimeSync());
// @ts-ignore
attempt("direct", () => crypto.generatePrimeSync());
// @ts-ignore
attempt("direct", () => crypto.checkPrime());
// @ts-ignore
attempt("direct", () => crypto.generatePrime());
// @ts-ignore
attempt("direct", () => crypto.checkPrimeSync(count(7n), count({}), count(1), count(2)));
console.log(evaluated);

// A captured function goes through the runtime's dispatcher, and throws the same.
const captured: any[] = [direct.checkPrimeSync, direct.generatePrimeSync, direct.checkPrime];
attempt("captured", () => captured[0](1.1));
attempt("captured", () => captured[0].call(null, 7n, { checks: "x" }));
attempt("captured", () => Reflect.apply(captured[1], null, ["x"]));
attempt("captured", () => captured[2](7n));

// The flags are read before the numbers, and both numbers before their range.
const order: any[] = [
  { safe: 1, add: "x" }, { bigint: 1, add: "x" }, { add: -1n, rem: "x" }, { add: 1n << 40n, rem: "x" },
  { add: 1n << 40n, rem: -1n }, { add: 12n, rem: 12n }, { rem: "x" },
];
for (const options of order) attempt("order", () => crypto.generatePrimeSync(16, options));
