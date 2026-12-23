// console.log and util.inspect of a Response: Node's fields and order, the body
// as a stream, and no effect on the body.
import { inspect } from "node:util";

console.log(new Response(null, { status: 204 }));
const plain = new Response("abc", { status: 201, statusText: "Made", headers: { "X-Id": "7" } });
console.log(plain);
console.log(await plain.text());
console.log(plain);

console.log(Response.json({ a: 1 }));
console.log(Response.redirect("http://example.com/next", 301));
console.log(Response.error());

const locked = new Response("x");
locked.body!.getReader();
console.log(inspect(locked).includes("locked: true"), locked.bodyUsed);
console.log(new Response(new ReadableStream({ start(c) { c.enqueue(new Uint8Array(1)); } })));

const copy = plain.bodyUsed ? new Response("y", plain) : plain;
console.log(copy.headers);
console.log(new Response("z", { headers: { "X-Id": "7" } }).clone());

class Reply extends Response {}
console.log(new Reply("sub"));

const small = new Response(null);
console.log({ a: { b: { c: { d: 1 }, small } } });
console.log([small], new Map([["k", small]]));
console.log(inspect(small, { depth: 0 }));
console.log(inspect(new Response("d"), { depth: 0 }));
console.log(inspect(small, { customInspect: false }));
console.log(inspect(small, { sorted: true }));
console.log(inspect(small, { breakLength: Infinity }));
