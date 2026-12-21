// A destructuring assignment whose value is used evaluates its right-hand
// side once, stores from that one value, and yields it.

let calls = 0;
function make(): any {
  calls++;
  return { a: calls, b: "b", c: "c" };
}

let a: any, b: any, rest: any;
const g: any = globalThis;
g.fresh = 0;

const r1 = ({ a, b } = make());
console.log("shorthand:", calls, a, b, r1.a);

calls = 0;
const r2 = ({ a: a, ...rest } = make());
console.log("key and rest:", calls, a, JSON.stringify(rest), r2.a);

calls = 0;
// @ts-ignore
const r3 = ({ a: fresh } = make());
console.log("existing global:", calls, g.fresh, r3.a);

calls = 0;
console.log("as an argument:", JSON.stringify(({ b } = make())), calls);

let x: any = { x: "inner", y: "y" };
const r4 = ({ x, y: b } = x);
console.log("source is a target:", x, b, JSON.stringify(r4));

// A user binding named like a compiler temporary is still the one stored.
let __perry_destruct_source: any = 0;
const input: any = { a: 1 };
const r5 = ({ a: __perry_destruct_source } = input);
console.log("source-like name:", __perry_destruct_source, r5 === input);
