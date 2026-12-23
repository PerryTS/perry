// Under getters, an object or function result follows the label and a primitive
// goes inside it. Only the label is compared for Response and Blob: Perry keeps
// them as native handles and does not print their name or fields.
import { inspect } from "node:util";
const s = Symbol("q");
const own = { get s() { return s; }, get n() { return null; }, get o() { return { a: 1 }; }, get f() { return () => 1; } };
console.log(inspect(own, { getters: true }));
const response = new Response("x");
const blob = new Blob(["x"]);
console.log(inspect({ get r() { return response; } }, { getters: true }).includes("[Getter] "));
console.log(inspect({ get b() { return blob; } }, { getters: true }).includes("[Getter] "));
