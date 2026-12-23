// console.log and util.inspect of a Headers: each name as it was first given,
// integer names first, repeated values joined.
import { inspect } from "node:util";

console.log(new Headers());
console.log(new Headers({ a: "1" }));
const headers = new Headers([["X-Foo", "1"], ["b", "2"], ["10", "ten"], ["2", "two"]]);
console.log(headers);
headers.append("x-foo", "3");
headers.append("Set-Cookie", "a=1");
headers.append("set-cookie", "b=2");
console.log(headers, headers.getSetCookie());
headers.set("x-FOO", "4");
headers.set("B", "5");
console.log(headers);
headers.delete("X-FOO");
headers.append("X-foo", "6");
console.log(headers);
console.log(new Headers(headers));
console.log([...headers.keys()]);

console.log({ headers }, [headers], new Set([new Headers({ q: "it's" })]));
console.log({ a: { b: { c: { headers: new Headers({ deep: "yes" }) } } } });
console.log(inspect(headers, { sorted: true }));
console.log(inspect(headers, { depth: 0 }));
console.log(inspect(headers, { compact: false }));
console.log(inspect(headers, { customInspect: false }));
console.log(new Headers({ accept: "application/json", "user-agent": "a-rather-long-agent/1.0", host: "example.com" }));

class Mine extends Headers {
  extra = 1;
}
console.log(new Mine({ "X-Y": "z" }));
console.log((await fetch("data:text/plain,hi")).headers);
console.log("%o|%O", new Headers({ a: "1" }), new Headers({ a: "1" }));
