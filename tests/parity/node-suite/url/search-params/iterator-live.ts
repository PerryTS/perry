// WHATWG URL: URLSearchParams iterators are "URLSearchParams Iterator"
// objects that walk the live list, so mutations during iteration are seen.

const sp = new URLSearchParams("a=1&b=2");
const it = sp.entries();
console.log(Object.prototype.toString.call(it));
console.log(String(it[Symbol.toStringTag]));
console.log(it[Symbol.iterator]() === it);
const proto = Object.getPrototypeOf(it);
console.log(Object.getOwnPropertyNames(proto).join(","));
console.log(Object.getPrototypeOf(proto) === Object.getPrototypeOf(Object.getPrototypeOf([].values())));
console.log(Object.getPrototypeOf(sp.keys()) === proto, Object.getPrototypeOf(sp.values()) === proto);
console.log(Object.getPrototypeOf(sp[Symbol.iterator]()) === proto);
console.log(typeof proto.next, proto.next.length);

// append during for-of over the params is seen
const seen: string[] = [];
for (const [k, v] of sp) {
  seen.push(k + "=" + v);
  if (k === "a") sp.append("c", "3");
}
console.log(seen.join("&"));

// delete during iteration shifts the list under the index
const sp2 = new URLSearchParams("x=1&y=2&z=3");
const order: string[] = [];
for (const k of sp2.keys()) {
  order.push(k);
  if (k === "x") sp2.delete("x");
}
console.log(order.join(","));

// manual next, no done latch: a pair appended after done is yielded
const sp3 = new URLSearchParams("p=1");
const vi = sp3.values();
console.log(JSON.stringify(vi.next()));
console.log(JSON.stringify(vi.next()));
sp3.append("q", "2");
console.log(JSON.stringify(vi.next()));
console.log(JSON.stringify(vi.next()));

// entries yields fresh pair arrays
const ei = new URLSearchParams("k=v").entries();
const r1 = ei.next();
console.log(Array.isArray(r1.value), JSON.stringify(r1));

// set / sort during iteration
const sp4 = new URLSearchParams("b=2&a=1&c=3");
const got: string[] = [];
const e4 = sp4.entries();
got.push(String(e4.next().value));
sp4.sort();
got.push(String(e4.next().value));
sp4.set("a", "9");
got.push(String(e4.next().value));
got.push(String(e4.next().done));
console.log(got.join(" | "));

// iterator of a URL's searchParams follows search updates
const u = new URL("https://h.example/p?m=1");
const ui = u.searchParams.keys();
u.search = "?n=2&o=3";
console.log(JSON.stringify([...ui]));

// spread, Array.from and Object.fromEntries
const sp5 = new URLSearchParams("a=1&a=2&b=3");
console.log(JSON.stringify([...sp5]), JSON.stringify(Array.from(sp5.keys())));
console.log(JSON.stringify(Object.fromEntries(sp5)), JSON.stringify(Object.fromEntries(sp5.entries())));

// subclass instance iterates its backing list
class R extends URLSearchParams {}
const r = new R("s=1&t=2");
const rs: string[] = [];
for (const [k, v] of r) rs.push(k + v);
console.log(rs.join(","), Object.prototype.toString.call(r.entries()));

// brand check of next
try {
  proto.next.call({});
  console.log("no throw");
} catch (e) {
  console.log((e as Error).constructor.name);
}

// own next override on an instance wins
const o = new URLSearchParams("a=1").keys() as any;
o.next = () => ({ value: "patched", done: false });
console.log(o.next().value);
