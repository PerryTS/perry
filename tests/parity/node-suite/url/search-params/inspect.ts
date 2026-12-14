// util.inspect / console.log / format("%o") of a URLSearchParams, its
// iterators and its subclasses print Node's form (#16261).
import { format, inspect } from "node:util";

const u = new URLSearchParams("a=1&b=two&a=3");
console.log(inspect(u));
console.log(u);
console.log(format("%o", u));
console.log(inspect(new URLSearchParams()));
console.log(inspect(new URL("https://x.test/p?q=1").searchParams));
console.log(inspect(u.keys()), inspect(u.entries()));
console.log(inspect(u.values()));
console.log(inspect({ nested: u }));
console.log(inspect({ it: u.keys(), e: u.entries() }));
console.log([u]);

class A extends URLSearchParams {
  tag = 1;
}
class B extends URLSearchParams {}
console.log(inspect(new A("a=1")));
console.log(inspect(new B("x=1&y=2")));
console.log(inspect(new B("x=1").entries()));

// A partly consumed iterator lists what it has yet to yield.
const it = u.values();
it.next();
console.log(inspect(it));
it.next();
it.next();
console.log(inspect(it));
console.log(inspect(new URLSearchParams().keys()));

// Quoting follows inspect's string rules.
console.log(inspect(new URLSearchParams("q=it's&r=\"x\"&s=a'b\"c")));

// Past breakLength the entries go one per line.
const long = new URLSearchParams();
for (let i = 0; i < 5; i++) long.append("key" + i, "value" + i);
console.log(inspect(long));
console.log(inspect(long.entries()));
console.log(inspect({ long }));
const keys7 = new URLSearchParams();
for (let i = 0; i < 7; i++) keys7.append("key" + i, "v");
console.log(inspect(keys7.keys()));

// Depth and %o.
console.log(inspect({ a: { b: { c: u } } }), inspect({ a: { b: u } }));
console.log(inspect({ a: { b: u.entries() } }));
console.log(format("%o", u.entries()));
console.log(String(u), format("%s", u));

// Controls and quotes inside the entries.
console.log(inspect(new URLSearchParams([["a\x00", "b\x85'\""]])));

// With customInspect off, Node's generic form: the tag beside the constructor.
class Sub extends URLSearchParams {}
console.log(inspect(new URLSearchParams("a=1"), { customInspect: false }));
console.log(inspect(new Sub("a=1"), { customInspect: false }));
console.log(inspect(new URLSearchParams("a=1").keys(), { customInspect: false }));
