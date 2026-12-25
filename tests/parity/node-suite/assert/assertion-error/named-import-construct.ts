// `new` over a named import of a native class makes the same object as
// `new module.Class()` (#17822).
import { Assert, AssertionError } from "node:assert";
import { AssertionError as Renamed } from "assert";
import { AssertionError as Strict } from "node:assert/strict";
import * as assert from "node:assert";
import { Server } from "node:http";
import { Script } from "node:vm";
import { Gzip as Zip } from "node:zlib";

const show = (label: string, make: () => any) => {
  try {
    const e = make();
    console.log(label, e instanceof Error, e instanceof assert.AssertionError, e.name, e.message, e.code, e.operator, e.actual, e.expected);
  } catch (e: any) {
    console.log(label, "threw", e.name, e.code);
  }
};
const options = [{ message: "spread" }] as const;
show("named", () => new AssertionError({ message: "a" }));
show("renamed", () => new Renamed({ message: "b", actual: 1, expected: 2, operator: "x" }));
show("strict", () => new Strict({ message: "c" }));
show("spread", () => new AssertionError(...options));
show("no options", () => new (AssertionError as any)());

const made = new AssertionError({ message: "i" });
console.log(made instanceof AssertionError, made.constructor === AssertionError);

const own: any = new Assert();
console.log(own instanceof Assert, typeof own.strictEqual, typeof own.throws);

console.log(new Script("1 + 1").runInThisContext());
const server: any = new Server();
console.log(server instanceof Server, typeof server.listen, server.listening);
const zip: any = new Zip();
console.log(zip instanceof Zip, typeof zip.write);

// A class of the program keeps its name.
const local = () => {
  class AssertionError {
    own = true;
  }
  return new AssertionError();
};
console.log(local());
