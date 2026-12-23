// Under getters, an object or function result follows the label and a
// primitive goes inside it. Response and Blob are native handles in Perry.
import { inspect } from "node:util";
const s = Symbol("q");
const own = { get s() { return s; }, get n() { return null; }, get o() { return { a: 1 }; }, get f() { return () => 1; } };
console.log(inspect(own, { getters: true }));
const response = new Response("x");
const blob = new Blob(["x"]);
console.log(/r: \[Getter\] Response/.test(inspect({ get r() { return response; } }, { getters: true })));
console.log(/b: \[Getter\] Blob/.test(inspect({ get b() { return blob; } }, { getters: true })));
