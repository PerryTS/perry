import { inspect } from "node:util";

class Failure extends Error {}
const make = (Kind: typeof Error, stack: (error: Error) => unknown) => {
  const error = new Kind("boom");
  (error as any).stack = stack(error);
  return error;
};

// A stack that holds the error itself.
for (const Kind of [Error, Failure]) {
  console.log(make(Kind, (error) => error));
  console.log(make(Kind, (error) => ({ error })));
  console.log(make(Kind, (error) => [error]));
}
const getter: any = new Error("getter");
Object.defineProperty(getter, "stack", { get: () => getter });
console.log(getter);
const first: any = new Error("first");
const second: any = new Error("second");
first.stack = { second };
second.stack = { first };
console.log(first);
console.log({ list: [make(Error, (error) => error)] });

// No depth limit applies to it.
console.log(make(Error, () => ({ a: { b: { c: { d: { e: 1 } } } } })));
console.log({ nested: make(Error, () => ({ a: 1, b: [1, 2] })) });
console.log([[make(Failure, () => new Map([["k", { v: 1 }]]))]]);

// Past the depth limit the class name stands alone, without a reference.
const deep: any = make(Failure, (error) => error);
deep.code = 1;
console.log({ a: { b: { c: deep } } }, inspect({ value: deep }, { depth: 0 }));

// Many nested stacks end without a crash.
let chain: any = new Error("last");
chain.stack = "end";
for (let i = 0; i < 100; i++) {
  const next: any = new Error("m");
  next.stack = chain;
  chain = next;
}
console.log(typeof inspect(chain));
