// Under getters, an object or function result follows the label and a primitive
// goes inside it. Response, Blob and Headers are objects with native state.
import { inspect } from "node:util";
const s = Symbol("q");
const own = { get s() { return s; }, get n() { return null; }, get o() { return { a: 1 }; }, get f() { return () => 1; } };
console.log(inspect(own, { getters: true }));
const response = new Response("x");
const blob = new Blob(["x"]);
const headers = new Headers({ a: "1" });
console.log(inspect({ get r() { return response; } }, { getters: true }));
console.log(inspect({ get b() { return blob; }, get h() { return headers; } }, { getters: true }));
