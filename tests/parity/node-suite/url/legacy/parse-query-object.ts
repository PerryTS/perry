// url.parse(s, true).query is querystring.parse(query): a null-prototype
// object; a repeated key holds an Array of its Strings; "+" decodes to a space.
import { parse } from "node:url";

const q = parse("https://example.com/p?a=1&b=x+y&a=2&c&a=3", true).query as any;
console.log("proto is null:", Object.getPrototypeOf(q) === null);
console.log("keys:", Object.keys(q).join(","));
console.log("a:", Array.isArray(q.a), JSON.stringify(q.a));
console.log("b:", JSON.stringify(q.b), "c:", JSON.stringify(q.c));
console.log("no inherited toString:", q.toString === undefined, "constructor:", q.constructor === undefined);
const empty = parse("https://example.com/p", true).query as any;
console.log("empty:", Object.keys(empty).length, Object.getPrototypeOf(empty) === null);
